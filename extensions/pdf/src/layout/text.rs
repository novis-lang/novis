//! The lines of each text block: shaped and broken by `parley`, aligned, hyphenated at a soft
//! hyphen, placed in the flow, and written out as glyph runs and decorations.
//!
//! A line the floats beside it leave no room starts below them (`Flow::roomy`). Not done
//! yet: a band with some room but narrower than the line's first word keeps the line there,
//! overflowing, where CSS 2.1 §9.5 moves it down; doing it needs each line's first unbreakable
//! width in `beside`. The ICU4X data the line breaker loads has no dictionary model for
//! Chinese and Japanese, so it prints an error per such paragraph and breaks by the UAX 14
//! pairs alone, which keep kinsoku.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

use parley::{
    FontFamily, FontFamilyName, FontFeatures, FontStyle, FontWeight, IndentOptions, InlineBox,
    Layout, LayoutContext, PositionedLayoutItem, RangedBuilder, StyleProperty, VerticalAlign,
    YieldData,
};

use super::block::Flow;
use super::inline::{Targets, blocks, is_bidi_control};
use super::margin;
use super::{
    Anchor, Atom, Block, Fact, Glyph, Inline, Item, Laid, MARGIN, Missing, Paint, Para, Span, Work,
    boxes,
};
use crate::Error;
use crate::assets::Assets;
use crate::css::{Color, Style, Styles};
use crate::fonts::Fonts;
use crate::paginate::Sheet;
use crate::parse::Dom;

/// How many times a document whose `target-counter()` reads a page is laid out at most
/// (`rule:core-classes/pdf-roster`).
const PASSES: usize = 5;

/// How many boxes laid out on their own may be inside each other: table cells and flex and grid
/// items (`rule:core-classes/pdf-one-engine`). Nested inline-blocks are laid out innermost first,
/// so they do not count. Each level is one [`Cx::down`] on the component's stack, about 21 KiB
/// for a flex or grid container in a release build, so 32 levels leave more than half of the
/// 2 MiB stack
/// `extensions/pdf/.cargo/config.toml` gives the component. A document nested deeper returns
/// `Invalid` naming the bound.
pub const MAX_DEPTH: usize = 32;

/// Lays `dom` out in pages with its computed `styles` and `fonts`.
///
/// A document whose generated content reads `target-counter()` is laid out again with the page
/// each `id` landed on and the counters at it in the pass before, until neither changes. When
/// they still change after [`PASSES`] passes, this returns `Runtime`. Each pass costs one layout
/// of the whole document, and only one pass is kept. Memory: the counters in scope at each `id`
/// that has any, per render.
pub fn layout(
    dom: &Dom,
    styles: &Styles,
    assets: &Assets<'_>,
    fonts: Fonts,
) -> Result<Laid, Error> {
    layout_keeping(dom, styles, assets, fonts).map(|(laid, _)| laid)
}

/// [`layout`], which also returns `fonts`, so another document can be laid out with the same
/// faces at the same indices.
pub fn layout_keeping(
    dom: &Dom,
    styles: &Styles,
    assets: &Assets<'_>,
    fonts: Fonts,
) -> Result<(Laid, Fonts), Error> {
    let mut fonts = fonts;
    let mut targets = Targets::new();
    for _ in 0..PASSES {
        let (laid, rest, landed, targeted) = pass(dom, styles, assets, fonts, &targets)?;
        if !targeted || landed == targets {
            return Ok((laid, rest));
        }
        fonts = rest;
        targets = landed;
    }
    Err(Error::Runtime(format!(
        "the page numbers target-counter() prints still changed after {PASSES} layout passes"
    )))
}

/// What one layout pass returns: the pages, the fonts to lay out the next pass with, the page
/// each `id` landed on, and whether generated content read a page from `targets`.
type Pass = (Laid, Fonts, Targets, bool);

/// One layout pass of `dom`, whose `target-counter()` prints the pages in `targets`.
fn pass(
    dom: &Dom,
    styles: &Styles,
    assets: &Assets<'_>,
    fonts: Fonts,
    targets: &Targets,
) -> Result<Pass, Error> {
    // The root element's `direction` decides whether the first page is a right or a left one.
    let rtl = dom.nodes[0]
        .children
        .iter()
        .find_map(|&at| styles.of(at))
        .is_some_and(|style| super::keyword(style, "direction") == Some("rtl"));
    let sheet = Sheet::new(&styles.pages, rtl);
    let first = sheet.page(0, false, None);
    let (blocks, atoms, mut images, spans, targeted, counted, work) = blocks(
        dom,
        styles,
        &fonts,
        assets,
        [first.content_width(), first.content_height()],
        &|name| sheet.page(0, false, Some(name)).content_width(),
        targets,
    )?;
    let mut cx = Cx {
        lcx: LayoutContext::new(),
        fonts,
        spans: &spans,
        missing: Vec::new(),
        placed: Vec::with_capacity(atoms.len()),
        waiting: Vec::with_capacity(atoms.len()),
        running: Vec::new(),
        strings: Vec::new(),
        heres: Vec::new(),
        ranges: BTreeMap::new(),
        depth: 0,
        deep: false,
        steps: 0,
        work,
    };
    // An inner inline-block comes before the one around it, so each one's inner boxes are
    // placed before it is laid out. A flex item waits for its container, which sizes it.
    for atom in atoms {
        if atom.item {
            cx.placed.push(Placed::empty());
            cx.waiting.push(Some(atom.blocks));
        } else {
            let placed = cx.atom(atom);
            cx.placed.push(placed);
            cx.waiting.push(None);
        }
    }
    let (heights, widths) = (sheet.clone(), sheet.clone());
    // A page's lines are as wide as its own content box, and its blocks were built at the
    // width of the first page of its name.
    let mut flow = Flow::paged(
        Box::new(move |page, name| heights.page(page, false, name).content_height()),
        Some(Box::new(move |page, name| {
            widths.page(page, false, name).content_width()
                - widths.page(0, false, name).content_width()
        })),
    );
    flow.rtl = rtl;
    cx.run(blocks, &mut flow);
    if cx.deep {
        return Err(too_deep());
    }
    while !flow.open.is_empty() {
        flow.close();
    }
    flow.land();
    flow.finish([MARGIN, first.content_width(), 0.0], None);
    cx.attribute(&mut flow);
    let mut landed = std::mem::take(&mut flow.landed);
    for (id, counters) in counted {
        if let Some(target) = landed.get_mut(&id) {
            target.counters = counters;
        }
    }
    let tops = std::mem::take(&mut flow.tops);
    let mut bookmarks = std::mem::take(&mut flow.bookmarks);
    // Each page was laid out with its content box at `MARGIN`, `MARGIN`, and is moved to its own.
    for (index, page) in flow.pages.iter_mut().enumerate() {
        let geometry = sheet.page(index, page.blank, page.name.as_deref());
        let (dx, dy) = (geometry.margin[3] - MARGIN, geometry.margin[0] - MARGIN);
        if dx != 0.0 || dy != 0.0 {
            page.items = std::mem::take(&mut page.items)
                .into_iter()
                .map(|item| shift(item, dx, dy))
                .collect();
            for (_, area) in &mut page.slots {
                area[0] += dx;
                area[1] += dy;
            }
        }
        page.geometry = geometry;
    }
    // An `id` or a heading at the very end lands on the last page.
    let last = flow.pages.len() - 1;
    let on_page = |page: usize, top: f32| {
        let page = page.min(last);
        (page, flow.pages[page].geometry.margin[0] + top)
    };
    let anchors = tops
        .into_iter()
        .map(|(id, (page, top))| (id, on_page(page, top)))
        .collect();
    for bookmark in &mut bookmarks {
        (bookmark.page, bookmark.y) = on_page(bookmark.page, bookmark.y);
    }
    // The margin boxes come last, when the page count is known, each with a text style of its
    // own after the document's.
    let root = styles
        .elements
        .iter()
        .flatten()
        .next()
        .cloned()
        .unwrap_or_default();
    margin::backgrounds(
        &mut flow.pages,
        &sheet,
        assets,
        &mut images,
        root.font_size(),
    )?;
    let Cx {
        lcx,
        fonts,
        missing,
        running,
        strings,
        steps,
        work,
        ..
    } = cx;
    let mut spans = spans;
    let found = margin::Index::new(&running, &strings);
    let boxes = margin::collect(&flow.pages, &sheet, &root, &fonts, &found, &mut spans);
    let mut cx = Cx {
        lcx,
        fonts,
        spans: &spans,
        missing,
        placed: Vec::new(),
        waiting: Vec::new(),
        running: Vec::new(),
        strings: Vec::new(),
        heres: Vec::new(),
        ranges: BTreeMap::new(),
        depth: 0,
        deep: false,
        steps: 0,
        work,
    };
    margin::draw(&mut cx, boxes, &mut flow.pages);
    if cx.deep {
        return Err(too_deep());
    }
    margin::facts(&mut flow.pages, &found);
    cx.work.margin_reads += found.reads.get();
    let laid = Laid {
        pages: flow.pages,
        images,
        faces: cx.fonts.faces.clone(),
        missing: cx.missing,
        anchors,
        bookmarks,
        steps: steps + cx.steps,
        work: cx.work,
    };
    Ok((laid, cx.fonts, landed, targeted))
}

/// What laying out every block shares: the shaping context, the fonts, the text styles, the
/// text no font has, each `inline-block` box laid out so far, and the blocks of each flex item
/// whose container is not laid out yet, both by their index in the list of atoms, and the
/// running elements and named strings met so far, what each [`Item::Here`] found, each table
/// cell's narrowest and widest content width by its atom once measured, how many boxes are
/// being laid out inside each other now, whether one was past [`MAX_DEPTH`], and how many
/// times a box was laid out down a flow of its own or its content width measured.
pub(super) struct Cx<'s> {
    lcx: LayoutContext<usize>,
    fonts: Fonts,
    spans: &'s [Span],
    pub(super) missing: Vec<Missing>,
    placed: Vec<Placed>,
    pub(super) waiting: Vec<Option<Vec<Block>>>,
    running: Vec<margin::Running>,
    strings: Vec<margin::Set>,
    heres: Vec<Option<Here>>,
    pub(super) ranges: BTreeMap<usize, (f32, f32)>,
    depth: usize,
    deep: bool,
    steps: usize,
    pub(super) work: Work,
}

/// What a box laid out on a page of its own met that belongs to the page the box is drawn on:
/// an `id` or a heading, a named string, a `data-mark` mark or a counter's value, or a running
/// element.
pub(super) enum Here {
    Anchor(Anchor),
    String {
        name: String,
        value: String,
        fact: Fact,
    },
    Running(margin::Running),
}

/// Takes every [`Item::Here`] off `items`, and returns each one's index and top, in order.
fn take_heres(items: &mut Vec<Item>) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    items.retain(|item| match item {
        Item::Here { at, y } => {
            out.push((*at, *y));
            false
        }
        _ => true,
    });
    out
}

/// The error of a document nested past [`MAX_DEPTH`].
fn too_deep() -> Error {
    Error::Invalid(format!(
        "the document has tables, flex containers or grid containers nested more than \
         {MAX_DEPTH} levels deep. A PDF lays out at most {MAX_DEPTH} levels."
    ))
}

/// An `inline-block` box laid out: its items with its margin box's top-left corner at 0, 0, the
/// margin box's width and height, its last and its first baseline from its top, `None` when it
/// has no line, its `vertical-align`, and the text no font has, whose page is set when the box
/// is drawn.
#[derive(Clone)]
pub(super) struct Placed {
    pub(super) items: Vec<Item>,
    width: f32,
    pub(super) height: f32,
    baseline: Option<f32>,
    pub(super) first: Option<f32>,
    align: VerticalAlign,
    pub(super) missing: Vec<Missing>,
}

impl Placed {
    /// The place of a flex item in the list of laid-out `inline-block` boxes.
    pub(super) fn empty() -> Placed {
        Placed {
            items: Vec::new(),
            width: 0.0,
            height: 0.0,
            baseline: None,
            first: None,
            align: VerticalAlign::BASELINE,
            missing: Vec::new(),
        }
    }
}

impl Cx<'_> {
    /// Lays `atom`'s blocks out on a page of their own with no height limit. A box with no
    /// `width` first narrows to its widest line laid out unbroken.
    fn atom(&mut self, atom: Atom) -> Placed {
        let Atom {
            mut blocks, align, ..
        } = atom;
        if let Some(Block::Open(g)) = blocks.first()
            && g.fill
        {
            let left = g.x + g.border[3] + g.padding[3];
            let room = g.width - g.border[1] - g.border[3] - g.padding[1] - g.padding[3];
            let by = room - self.widest(&blocks, left, room, true).min(room);
            if by > 0.0 {
                narrow(&mut blocks, by);
            }
        }
        self.lay(blocks, align)
    }

    /// Lays the blocks of one box, from its opening to its close, out on a page of their own
    /// with no height limit, its margin box's top-left corner at 0, 0.
    pub(super) fn lay(&mut self, blocks: Vec<Block>, align: VerticalAlign) -> Placed {
        let width = match blocks.first() {
            Some(Block::Open(g)) => g.margin[3] + g.width + g.margin[1],
            _ => 0.0,
        };
        let (flow, missing) = self.down(blocks, Flow::new(f32::INFINITY));
        Placed {
            items: flow
                .pages
                .into_iter()
                .flat_map(|page| page.items)
                .map(|item| shift(item, 0.0, -MARGIN))
                .collect(),
            width,
            height: flow.cursor + flow.pending.get(),
            baseline: flow.baseline,
            first: flow.first,
            align,
            missing,
        }
    }

    /// Lays the blocks of one box that cuts off its content at its `height` out on a page of
    /// their own, and places the box whole on `flow`. What is cut off adds no page.
    fn monolith(&mut self, group: Vec<Block>, flow: &mut Flow) {
        let Some(Block::Open(g)) = group.first() else {
            return;
        };
        let g = g.clone();
        let placed = self.lay(group, VerticalAlign::BASELINE);
        let height =
            g.border[0] + g.padding[0] + g.height.unwrap_or(0.0) + g.padding[2] + g.border[2];
        let top = flow.monolith(&g, height);
        let page = flow.pages.len();
        let dy = MARGIN + top - g.margin[0];
        let items = &mut flow.page().items;
        items.extend(placed.items.into_iter().map(|item| shift(item, 0.0, dy)));
        carry(&mut self.missing, placed.missing, page as u64);
    }

    /// Lays the blocks of one box, from its opening to its close, down `flow`, its margin box's
    /// top-left corner at the top-left corner of the first page's content. Returns the flow
    /// and the text no font has.
    pub(super) fn down(&mut self, mut blocks: Vec<Block>, mut flow: Flow) -> (Flow, Vec<Missing>) {
        self.steps += 1;
        let outside = std::mem::take(&mut self.missing);
        // The box's own close is the last block. Its edges are placed before its content and
        // after it, so no margin inside collapses through them.
        blocks.pop();
        let mut blocks = blocks.into_iter();
        // The box's padding box: its left edge, width, top and bottom border width.
        let mut padding_box = [0.0; 4];
        if let Some(Block::Open(g)) = blocks.next() {
            padding_box = [
                g.x + g.border[3],
                g.width - g.border[1] - g.border[3],
                g.margin[0] + g.border[0],
                g.border[2],
            ];
            flow.open(g);
            flow.place(0.0);
        }
        // Past the bound the box is laid out empty, and the pass returns the error.
        if self.depth < MAX_DEPTH {
            self.depth += 1;
            self.run(blocks, &mut flow);
            self.depth -= 1;
        } else {
            self.deep = true;
        }
        flow.contain();
        flow.place(0.0);
        while !flow.open.is_empty() {
            flow.close();
        }
        let [left, room, top, bottom] = padding_box;
        let bottom = flow.cursor - bottom;
        flow.finish([left, room, top], Some(bottom));
        let missing = std::mem::replace(&mut self.missing, outside);
        (flow, missing)
    }

    /// The width `blocks` need from the content box's left edge `left`: with no line broken but
    /// at a forced break when `max` is true, and with every line broken where it can be when it
    /// is false. A text block `room` wide is as wide as that content box. A float needs its
    /// margin box, and with no line broken the floats before a text block and in it sit beside
    /// its first line, so their widths add to that line's.
    pub(super) fn widest(&mut self, blocks: &[Block], left: f32, room: f32, max: bool) -> f32 {
        self.steps += 1;
        let mut need: f32 = 0.0;
        // The floats since the last block that is not a float, side by side.
        let mut ahead: f32 = 0.0;
        for block in blocks {
            let float = matches!(block, Block::Float { .. });
            match block {
                Block::Text {
                    text,
                    spans: runs,
                    para,
                    width,
                    marker: false,
                    inline,
                    atoms,
                    floats,
                    ..
                } => {
                    let (shaped, _) = self.shape(text, runs, para, inline, atoms, &[]);
                    let widths = shaped.calculate_content_widths();
                    let beside = floats.iter().map(|(_, float)| self.float_width(float));
                    let content = if max {
                        ahead + widths.max + beside.sum::<f32>()
                    } else {
                        beside.fold(widths.min, f32::max)
                    };
                    need = need.max(content + room - width);
                }
                Block::Float { x, .. } => {
                    let own = self.float_width(block);
                    ahead = if max { ahead + own } else { own };
                    need = need.max(x + ahead - left);
                }
                Block::Image { x, width, .. } => need = need.max(x + width - left),
                Block::Flex(flex) => need = need.max(flex.x + flex.width - left),
                Block::Table(table) => {
                    need = need.max(table.x + self.table_need(table, max) - left);
                }
                Block::Open(g) if !g.fill => need = need.max(g.x + g.width + g.margin[1] - left),
                _ => {}
            }
            if !float {
                ahead = 0.0;
            }
        }
        need
    }

    /// The width of the margin box the [`Block::Float`] `float` was laid out as, and 0 for any
    /// other block.
    fn float_width(&self, float: &Block) -> f32 {
        match float {
            Block::Float { atom, .. } => self.placed[*atom].width,
            _ => 0.0,
        }
    }

    /// A text block's text shaped and not yet broken into lines, aligned as its paragraph
    /// is once broken, with where its boxes are in the text `parley` lays out. Each side of
    /// an inline box is an empty `parley` inline box as wide as its margin, border and
    /// padding, and each `inline-block` box one as big as its margin box. Each `leader()` is
    /// one as wide as `leaders` gives at its byte offset, after the boxes of the
    /// `inline-block`s. Memory: a copy of `text` with three bytes more per box, per shaping
    /// of a paragraph that has any box.
    fn shape(
        &mut self,
        text: &str,
        runs: &[(Range<usize>, usize)],
        para: &Para,
        inline: &[Inline],
        atoms: &[(usize, usize)],
        leaders: &[(usize, f32)],
    ) -> (Layout<usize>, Objects) {
        let spans = self.spans;
        // Each box at its byte offset in `text`, and whether its character takes its style
        // from the text after it, as the side an inline box's text starts at does.
        let mut boxes: Vec<(usize, bool, InlineBox)> = Vec::new();
        for (i, b) in inline.iter().enumerate() {
            let (m, g) = (&b.geometry.margin, &b.geometry);
            let left = m[3] + g.border[3] + g.padding[3];
            let right = g.padding[1] + g.border[1] + m[1];
            // The space at the start of the text is on the side the text starts at.
            let (start, end) = if b.rtl { (right, left) } else { (left, right) };
            let sides = [(b.range.start, start), (b.range.end, end)];
            for (side, (index, width)) in sides.into_iter().enumerate() {
                if width > 0.0 {
                    let id = (2 * i + side) as u64;
                    boxes.push((index, side == 0, flat(id, width)));
                }
            }
        }
        for (k, (index, atom)) in atoms.iter().enumerate() {
            let placed = &self.placed[*atom];
            let atom = InlineBox {
                id: (2 * inline.len() + k) as u64,
                index: 0,
                width: placed.width,
                height: placed.height,
                baseline: placed.baseline,
                vertical_align: placed.align,
            };
            boxes.push((*index, false, atom));
        }
        for (k, (index, width)) in leaders.iter().enumerate() {
            let id = (2 * inline.len() + atoms.len() + k) as u64;
            boxes.push((*index, false, flat(id, *width)));
        }
        // The boxes at one offset keep the order they were pushed in.
        boxes.sort_by_key(|(index, ..)| *index);
        let (laid, objects) = Objects::insert(text, boxes.iter_mut().map(|b| (b.0, &mut b.2)));
        let mut builder = self
            .lcx
            .ranged_builder(&mut self.fonts.context, &laid, 1.0, false);
        builder.set_base_direction(para.direction);
        builder.push_default(para.line_height);
        builder.push_default(StyleProperty::WordBreak(para.word_break));
        builder.push_default(StyleProperty::OverflowWrap(para.overflow_wrap));
        builder.push_default(StyleProperty::TextWrapMode(para.wrap));
        // The root style is the block's own, which `middle`, `text-top` and `text-bottom`
        // measure against. A block's `vertical-align` moves nothing.
        for property in properties(&spans[para.span], para.span) {
            if !matches!(property, StyleProperty::VerticalAlign(_)) {
                builder.push_default(property);
            }
        }
        for (range, index) in runs {
            push_span(&mut builder, &spans[*index], *index, objects.inside(range));
        }
        // A box's character takes the style of the text before it, or of the text after it
        // when there is none before it in a span. A box aligns in that style's span. Its
        // letter spacing is zero: the box's own width is all the room it takes, as in CSS,
        // where letter spacing goes between characters and never beside a box's edge.
        let run_at = |at: usize| {
            let i = runs.partition_point(|(r, _)| r.end <= at);
            runs.get(i)
                .filter(|(r, _)| r.contains(&at))
                .map(|(_, s)| *s)
        };
        for (index, after, inline_box) in boxes {
            let before = index.checked_sub(1).and_then(run_at);
            let span = if after {
                run_at(index).or(before)
            } else {
                before.or_else(|| run_at(index))
            };
            let at = inline_box.index;
            if let Some(span) = span {
                push_span(&mut builder, &spans[span], span, at..at + OBJECT.len_utf8());
            }
            builder.push(
                StyleProperty::LetterSpacing(0.0),
                at..at + OBJECT.len_utf8(),
            );
            builder.push_inline_box(inline_box);
        }
        let mut shaped = builder.build(&laid);
        shaped.set_text_indent(para.indent, IndentOptions::default());
        shaped.set_alignment(para.align, para.options());
        (shaped, objects)
    }

    /// How tall the box whose blocks are `blocks`, from its opening to its close, is from its
    /// top border edge to its bottom one, laid out on a page of its own. Every `inline-block`
    /// box, running element and named string it takes is put back, so laying it out again
    /// draws and sets them.
    fn measure(&mut self, blocks: Vec<Block>) -> f32 {
        let mut atoms = Vec::new();
        self.atoms_in(&blocks, &mut atoms);
        let saved: Vec<(usize, Placed, Option<Vec<Block>>)> = atoms
            .into_iter()
            .map(|a| (a, self.placed[a].clone(), self.waiting[a].clone()))
            .collect();
        let (running, strings, heres) = (self.running.len(), self.strings.len(), self.heres.len());
        let margin = match blocks.first() {
            Some(Block::Open(g)) => g.margin[0] + g.margin[2],
            _ => 0.0,
        };
        let height = self.lay(blocks, VerticalAlign::BASELINE).height;
        self.running.truncate(running);
        self.strings.truncate(strings);
        self.heres.truncate(heres);
        for (a, placed, waiting) in saved {
            self.placed[a] = placed;
            self.waiting[a] = waiting;
        }
        height - margin
    }

    /// The blocks that measure as the start of the box or paragraph `unit` up to the end of its
    /// first paragraph's `orphans` lines: each box opened before that paragraph with no bottom
    /// edge and no least height, then a spacer as tall as those lines. `None` when something
    /// other than a box, a tag, a string or a target comes before the first paragraph.
    fn head(&mut self, unit: &[Block]) -> Option<Vec<Block>> {
        let mut out = Vec::new();
        let mut depth = 0;
        for block in unit {
            match block {
                Block::Open(g) => {
                    let mut g = g.clone();
                    g.margin[2] = 0.0;
                    g.border[2] = 0.0;
                    g.padding[2] = 0.0;
                    g.min_content = 0.0;
                    out.push(Block::Open(g));
                    depth += 1;
                }
                Block::Tag(_) | Block::String { .. } | Block::Target(_) => out.push(block.clone()),
                Block::Text {
                    text,
                    spans: runs,
                    para,
                    width,
                    marker: false,
                    inline,
                    atoms,
                    leaders,
                    ..
                } => {
                    let room: Vec<(usize, f32)> =
                        leaders.iter().map(|(at, ..)| (*at, 0.0)).collect();
                    let (mut shaped, objects) = self.shape(text, runs, para, inline, atoms, &room);
                    break_lines(&mut shaped, text, &objects, *width, &[], 0.0);
                    let lines: f32 = line_heights(&shaped)
                        .into_iter()
                        .take(para.orphans.max(1))
                        .sum();
                    let mut spacer = super::block::geometry(&Style::default(), 0.0, 0.0);
                    spacer.min_content = lines;
                    out.push(Block::Open(spacer));
                    out.push(Block::Close);
                    out.extend(std::iter::repeat_n(Block::Close, depth));
                    return Some(out);
                }
                // A list marker takes no height of its own.
                Block::Text { marker: true, .. } => {}
                _ => return None,
            }
        }
        None
    }

    /// Pushes onto `out` the index of every atom `blocks` lay out, a flex item's own included.
    fn atoms_in(&self, blocks: &[Block], out: &mut Vec<usize>) {
        for block in blocks {
            match block {
                Block::Float { atom, .. }
                | Block::Absolute { atom, .. }
                | Block::Running { atom, .. } => out.push(*atom),
                Block::Text { atoms, floats, .. } => {
                    out.extend(atoms.iter().map(|(_, a)| *a));
                    for (_, float) in floats {
                        if let Block::Float { atom, .. } = float {
                            out.push(*atom);
                        }
                    }
                }
                Block::Flex(flex) => {
                    for (atom, _) in &flex.items {
                        out.push(*atom);
                        if let Some(inner) = &self.waiting[*atom] {
                            self.atoms_in(inner, out);
                        }
                    }
                }
                Block::Table(table) => {
                    let cells = table
                        .rows
                        .iter()
                        .flat_map(|r| r.cells.iter().map(|c| c.atom));
                    for atom in cells.chain(table.captions.iter().map(|(a, _)| *a)) {
                        out.push(atom);
                        if let Some(inner) = &self.waiting[atom] {
                            self.atoms_in(inner, out);
                        }
                    }
                }
                Block::Open(_)
                | Block::Close
                | Block::Image { .. }
                | Block::String { .. }
                | Block::Target(_)
                | Block::Tag(_) => {}
            }
        }
    }

    /// Records `here` on the page the next box placed starts on. In the document's flow that page
    /// is known now. In a box laid out on a page of its own, an [`Item::Here`] at the cursor
    /// waits until [`Cx::attribute`] finds the page the box is drawn on.
    pub(super) fn note(&mut self, flow: &mut Flow, here: Here) {
        if self.depth > 0 {
            self.heres.push(Some(here));
            let y = MARGIN + flow.cursor;
            flow.page().items.push(Item::Here {
                at: self.heres.len() - 1,
                y,
            });
            return;
        }
        if let Here::Anchor(anchor) = here {
            flow.target(anchor);
            return;
        }
        let page = flow.landing();
        let y = if page == flow.pages.len() - 1 {
            flow.cursor
        } else {
            0.0
        };
        let top = flow.at_top();
        self.land(flow, here, page, y, top);
    }

    /// Records `here` at `y` on the page at index `page`, at the page's top when `top`. What a
    /// running element met is on the running element's page.
    fn land(&mut self, flow: &mut Flow, here: Here, page: usize, y: f32, top: bool) {
        match here {
            Here::Anchor(anchor) => flow.put(anchor, page, y),
            Here::String { name, value, fact } => self.strings.push(margin::Set {
                name,
                value,
                page,
                y,
                top,
                fact,
            }),
            Here::Running(mut running) => {
                for (at, _) in take_heres(&mut running.items) {
                    if let Some(inner) = self.heres[at].take() {
                        self.land(flow, inner, page, y, top);
                    }
                }
                running.page = page;
                running.y = y;
                running.top = top;
                self.running.push(running);
            }
        }
    }

    /// Lands what each [`Item::Here`] on `flow`'s pages found on the page it is drawn on, the
    /// first copy of each, and takes the items off. The named strings, marks, running elements
    /// and headings are then in page order, and from the top of each page down.
    fn attribute(&mut self, flow: &mut Flow) {
        for page in 0..flow.pages.len() {
            for (at, y) in take_heres(&mut flow.pages[page].items) {
                if let Some(here) = self.heres[at].take() {
                    self.land(flow, here, page, y - MARGIN, false);
                }
            }
        }
        let order = |a: (usize, f32), b: (usize, f32)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1));
        self.strings
            .sort_by(|a, b| order((a.page, a.y), (b.page, b.y)));
        self.running
            .sort_by(|a, b| order((a.page, a.y), (b.page, b.y)));
        flow.bookmarks
            .sort_by(|a, b| order((a.page, a.y), (b.page, b.y)));
    }

    /// Lays `blocks` out down `flow`.
    fn run(&mut self, blocks: impl IntoIterator<Item = Block>, flow: &mut Flow) {
        // The items of a list marker waiting for the line it is drawn beside.
        let mut marker: Option<Vec<Item>> = None;
        let mut blocks = blocks.into_iter();
        // The blocks read ahead and waiting to be laid out, last first: a box with
        // `break-inside: avoid` and the boxes a `break-after` or `break-before` of `avoid` keeps
        // with it, measured, or the block after a paragraph, read to see whether it is one.
        let mut ahead: Vec<Block> = Vec::new();
        // Whether the next block is the first of a group just measured.
        let mut grouped = false;
        while let Some(block) = ahead.pop().or_else(|| blocks.next()) {
            let leads = match &block {
                Block::Open(g) => g.breaks[0].is_none() && (g.avoid || g.joined[1]),
                Block::Text { marker: false, .. } | Block::Image { .. } => true,
                _ => false,
            };
            if leads && !std::mem::take(&mut grouped) && flow.paginates() {
                let (avoid, top, after, bottom) = match &block {
                    Block::Open(g) => (g.avoid, g.margin[0], g.joined[1], g.margin[2]),
                    _ => (false, 0.0, false, 0.0),
                };
                let boxed = matches!(block, Block::Open(_));
                let mut group = vec![block];
                if boxed {
                    rest_of_box(&mut group, &mut ahead, &mut blocks);
                }
                let joined = join(&mut group, after, &mut ahead, &mut blocks);
                if avoid || joined.is_some() {
                    // The group is measured inside a box with no edges, which adds nothing.
                    let wrapper = super::block::geometry(&Style::default(), 0.0, 0.0);
                    let mut wrapped = vec![Block::Open(wrapper.clone())];
                    wrapped.extend(group.iter().cloned());
                    wrapped.push(Block::Close);
                    let last = joined.map_or(bottom, |j| j.0);
                    let mut height = self.measure(wrapped) - top - last;
                    // A group taller than a page splits in its last box, so the boxes before
                    // it are kept with that box's first lines alone (its orphans).
                    if let Some((_, start)) = joined
                        && height > flow.next_limit() + super::block::FIT
                        && let Some(head) = self.head(&group[start..])
                    {
                        let mut wrapped = vec![Block::Open(wrapper)];
                        wrapped.extend(group[..start].iter().cloned());
                        wrapped.extend(head);
                        wrapped.push(Block::Close);
                        height = self.measure(wrapped) - top;
                    }
                    flow.keep(top, height);
                }
                ahead.extend(group.into_iter().rev());
                grouped = true;
                continue;
            }
            grouped = false;
            match block {
                Block::Open(geometry) if flow.whole(&geometry) => {
                    let mut group = vec![Block::Open(geometry)];
                    rest_of_box(&mut group, &mut ahead, &mut blocks);
                    self.monolith(group, flow);
                }
                Block::Open(geometry) => flow.open(geometry),
                Block::Close => flow.close(),
                Block::Flex(flex) => self.flex(*flex, flow),
                Block::Table(table) => self.table(table, flow),
                float @ Block::Float { .. } => {
                    place_float(&mut self.placed, &mut self.missing, flow, &float);
                }
                Block::Absolute {
                    atom,
                    x,
                    insets,
                    z,
                    fixed,
                } => {
                    let placed = &mut self.placed[atom];
                    let size = (placed.width, placed.height);
                    let items = std::mem::take(&mut placed.items);
                    let lost = std::mem::take(&mut placed.missing);
                    flow.absolute(items, size, x, insets, z, fixed);
                    carry(&mut self.missing, lost, flow.pages.len() as u64);
                }
                Block::Running { atom, name } => {
                    let placed = &mut self.placed[atom];
                    let running = margin::Running {
                        name,
                        page: 0,
                        y: 0.0,
                        top: false,
                        items: std::mem::take(&mut placed.items),
                        size: [placed.width, placed.height],
                        missing: std::mem::take(&mut placed.missing),
                    };
                    self.note(flow, Here::Running(running));
                }
                Block::String { name, value, fact } => {
                    self.note(flow, Here::String { name, value, fact });
                }
                Block::Target(anchor) => self.note(flow, Here::Anchor(anchor)),
                Block::Tag(role) => flow.page().items.push(match role {
                    Some(role) => Item::Tag(role),
                    None => Item::Untag,
                }),
                Block::Image {
                    image,
                    x,
                    width,
                    height,
                    draw: [dx, dy, w, h],
                } => {
                    let y = MARGIN + flow.place(height);
                    // A hidden picture has nothing to draw.
                    if w <= 0.0 || h <= 0.0 {
                        continue;
                    }
                    // A picture past any edge of its box is drawn in a group clipped to the box.
                    let outside =
                        dx < -0.01 || dy < -0.01 || dx + w > width + 0.01 || dy + h > height + 0.01;
                    let items = &mut flow.page().items;
                    if outside {
                        items.push(Item::Begin {
                            opacity: 1.0,
                            clip: Some(boxes::rect(x, y, width, height)),
                            transform: None,
                        });
                    }
                    items.push(Item::Image {
                        image,
                        x: x + dx,
                        y: y + dy,
                        width: w,
                        height: h,
                    });
                    if outside {
                        items.push(Item::End);
                    }
                }
                Block::Text {
                    text,
                    spans: runs,
                    para,
                    x: left,
                    width,
                    marker: is_marker,
                    inline,
                    atoms,
                    leaders,
                    floats,
                } => {
                    let spans = self.spans;
                    // The character each leader repeats, with its span's index.
                    let fills: Vec<Option<(Mark, usize)>> = leaders
                        .iter()
                        .map(|(_, index, fill)| {
                            mark(&mut self.lcx, &mut self.fonts, &spans[*index], *index, fill)
                                .map(|m| (m, *index))
                        })
                        .collect();
                    // The hyphen of each span a soft hyphen is in, by the span's index.
                    let mut hyphens: Vec<(usize, Mark)> = Vec::new();
                    for (range, index) in &runs {
                        if text[range.clone()].contains(SOFT_HYPHEN)
                            && !hyphens.iter().any(|(at, _)| at == index)
                            && let Some(hyphen) = mark(
                                &mut self.lcx,
                                &mut self.fonts,
                                &spans[*index],
                                *index,
                                &spans[*index].hyphen,
                            )
                        {
                            hyphens.push((*index, hyphen));
                        }
                    }
                    // The ellipsis of a cut line, in the first run's style, with that run's index.
                    let ellipsis = runs
                        .first()
                        .filter(|_| para.ellipsis && !is_marker)
                        .and_then(|(_, index)| {
                            mark(
                                &mut self.lcx,
                                &mut self.fonts,
                                &spans[*index],
                                *index,
                                ELLIPSIS,
                            )
                            .map(|e| (e, *index))
                        });
                    let mut room: Vec<(usize, f32)> =
                        leaders.iter().map(|(at, ..)| (*at, 0.0)).collect();
                    let (mut shaped, mut objects) =
                        self.shape(&text, &runs, &para, &inline, &atoms, &room);
                    let widest = hyphens.iter().map(|(_, h)| h.advance).fold(0.0, f32::max);
                    // The lines are as wide as the page they start on lays them out.
                    let built = width;
                    let mut width = if is_marker {
                        width
                    } else {
                        width + flow.stretch()
                    };
                    // The left edge and width of each line beside a float. A line's room
                    // depends on its height and the lines above it, so the text is broken
                    // again until the lines keep the room they were broken in.
                    let mut bands: Vec<(f32, f32)> = Vec::new();
                    for pass in 0..4 {
                        break_lines(&mut shaped, &text, &objects, width, &bands, widest);
                        if is_marker || !flow.has_floats() || pass == 3 {
                            break;
                        }
                        let next = beside(&shaped, flow, &[], left, width);
                        if next == bands {
                            break;
                        }
                        bands = next;
                    }
                    // Each leader takes the room left on its line, shared with the other
                    // leaders there, and the text is shaped and broken again with it.
                    if !leaders.is_empty() {
                        let first = 2 * inline.len() + atoms.len();
                        for (i, line) in shaped.lines().enumerate() {
                            let ids: Vec<usize> = line
                                .items()
                                .filter_map(|item| match item {
                                    PositionedLayoutItem::InlineBox(b) => {
                                        (b.id as usize).checked_sub(first)
                                    }
                                    PositionedLayoutItem::GlyphRun(_) => None,
                                })
                                .collect();
                            let m = line.metrics();
                            let line_width = bands.get(i).map_or(width, |b| b.1);
                            let free = line_width - (m.indent + m.advance - m.hanging_advance);
                            for k in &ids {
                                if let Some(r) = room.get_mut(*k) {
                                    r.1 = (free / ids.len() as f32 - 0.01).max(0.0);
                                }
                            }
                        }
                        (shaped, objects) = self.shape(&text, &runs, &para, &inline, &atoms, &room);
                        break_lines(&mut shaped, &text, &objects, width, &bands, widest);
                    }
                    let Cx {
                        fonts,
                        missing,
                        placed,
                        ..
                    } = &mut *self;
                    let rtl = shaped.is_rtl();
                    let mut heights = line_heights(&shaped);
                    // The line the next page starts with, chosen at the paragraph's first line
                    // and again at each break.
                    let mut next_break = None;
                    let mut plan = !is_marker;
                    let mut next_float = 0;
                    let mut i = 0;
                    while i < shaped.len() {
                        while plan || next_break == Some(i) {
                            if next_break == Some(i) {
                                flow.break_page();
                                // A page of another width breaks the lines again from this one,
                                // and keeps the lines before it as they were placed.
                                let now = built + flow.stretch();
                                if (now - width).abs() > 0.01 {
                                    bands = (0..i)
                                        .map(|k| bands.get(k).copied().unwrap_or((left, width)))
                                        .collect();
                                    width = now;
                                    break_lines(
                                        &mut shaped,
                                        &text,
                                        &objects,
                                        width,
                                        &bands,
                                        widest,
                                    );
                                    heights = line_heights(&shaped);
                                }
                            }
                            next_break = flow
                                .room()
                                .and_then(|room| kept(&heights[i..], room, &para))
                                .map(|at| i + at);
                            plan = false;
                        }
                        // The floats in this line are placed at its top. The lines from it are
                        // then broken again beside them, and the break is planned again.
                        let end = match shaped.get(i) {
                            Some(line) if i + 1 < shaped.len() => {
                                objects.text(line.text_range().end)
                            }
                            _ => usize::MAX,
                        };
                        let mut met = false;
                        while let Some((at, float)) = floats.get(next_float)
                            && *at < end
                        {
                            place_float(placed, missing, flow, float);
                            next_float += 1;
                            met = true;
                        }
                        if met {
                            let kept: Vec<(f32, f32)> = (0..i)
                                .map(|k| bands.get(k).copied().unwrap_or((left, width)))
                                .collect();
                            for _ in 0..4 {
                                let next = beside(&shaped, flow, &kept, left, width);
                                if next == bands {
                                    break;
                                }
                                bands = next;
                                break_lines(&mut shaped, &text, &objects, width, &bands, widest);
                            }
                            heights = line_heights(&shaped);
                            plan = true;
                            continue;
                        }
                        let line = shaped.get(i).expect("a line at each index below the count");
                        let height = heights[i];
                        // A line the floats leave no room starts below them, as `beside` put it.
                        if !is_marker && flow.has_floats() {
                            flow.lower(flow.roomy(flow.next_top(), height, left, width));
                        }
                        let (left, width) = bands.get(i).copied().unwrap_or((left, width));
                        let metrics = line.metrics();
                        // A marker is drawn on baseline 0 and moved down to the next line's.
                        let top = if is_marker { 0.0 } else { flow.place(height) };
                        let page_number = flow.pages.len() as u64;
                        let baseline = if is_marker {
                            0.0
                        } else {
                            MARGIN + top + (metrics.baseline - metrics.block_min_coord)
                        };
                        if !is_marker {
                            flow.baseline = Some(baseline - MARGIN);
                            flow.first = flow.first.or(flow.baseline);
                        }
                        // Each span's baseline on the page, which its `vertical-align` moves.
                        let shifted: Vec<(usize, f32)> = line
                            .items()
                            .filter_map(|item| match item {
                                PositionedLayoutItem::GlyphRun(run) => {
                                    Some((run.style().brush, run.baseline()))
                                }
                                PositionedLayoutItem::InlineBox(_) => None,
                            })
                            .collect();
                        let baseline_of = |index: usize| {
                            shifted
                                .iter()
                                .find(|(at, _)| *at == index)
                                .map_or(baseline, |(_, y)| baseline + y - metrics.baseline)
                        };
                        // The line's range of the block's text, without the boxes' characters.
                        let line_range = objects.text_range(line.text_range());
                        let line_text = &text[line_range.clone()];
                        // An outside marker of a right-to-left item starts at the content box's
                        // right edge.
                        let mut x = match (is_marker, rtl) {
                            (true, true) => left + width,
                            (true, false) => left - metrics.advance,
                            (false, _) => left + metrics.inline_min_coord + metrics.offset,
                        };
                        // The window of a line wider than its box, which leaves room for the
                        // ellipsis at the line's end: the right in a left-to-right paragraph.
                        let wide = metrics.indent + metrics.advance - metrics.hanging_advance;
                        let cut = (ellipsis.is_some() && wide > width + 0.01).then(|| {
                            let room = ellipsis.as_ref().map_or(0.0, |(e, _)| e.advance);
                            if rtl {
                                (left + room, left + width)
                            } else {
                                (left, left + width - room)
                            }
                        });
                        // The left and right of the clusters a cut line draws, and whether a cluster
                        // was left out in a left-to-right one.
                        let mut kept: Option<(f32, f32)> = None;
                        let mut past = false;
                        let mut items = Vec::new();
                        // The left, top, right and bottom of each inline box's text on the line.
                        let mut around: Vec<Option<[f32; 4]>> = vec![None; inline.len()];
                        for run in line.runs() {
                            let face = fonts
                                .face_index(run.font().data.data())
                                .expect("the font context holds only the render's faces");
                            let font_metrics = run.font_metrics();
                            // One item per span the run's clusters change between: the span, the
                            // pen's start, the glyphs and their advance.
                            let mut current: Option<(usize, f32, Vec<Glyph>, f32)> = None;
                            let mut gap: Option<(String, usize)> = None;
                            let finish =
                                |current: Option<(usize, f32, Vec<Glyph>, f32)>,
                                 items: &mut Vec<Item>| {
                                    let Some((index, start, glyphs, advance)) = current else {
                                        return;
                                    };
                                    let span = &spans[index];
                                    if span.hidden {
                                        return;
                                    }
                                    let baseline = baseline_of(index);
                                    for (color, offset, size) in [
                                        (
                                            span.underline,
                                            font_metrics.underline_offset,
                                            font_metrics.underline_size,
                                        ),
                                        (
                                            span.strike,
                                            font_metrics.strikethrough_offset,
                                            font_metrics.strikethrough_size,
                                        ),
                                    ] {
                                        if let Some(color) = color {
                                            items.push(boxes::fill(
                                                boxes::rect(
                                                    start,
                                                    baseline - offset - size / 2.0,
                                                    advance,
                                                    size.max(0.5),
                                                ),
                                                color,
                                            ));
                                        }
                                    }
                                    if !glyphs.is_empty() {
                                        items.push(Item::Text {
                                            face,
                                            size: run.font_size(),
                                            descent: font_metrics.descent,
                                            x: start,
                                            y: baseline,
                                            color: span.color,
                                            glyphs,
                                            text: line_text.to_owned(),
                                        });
                                    }
                                    if let Some(href) = &span.link
                                        && advance > 0.0
                                    {
                                        items.push(Item::Link {
                                            href: href.clone(),
                                            x: start,
                                            y: baseline - font_metrics.ascent,
                                            width: advance,
                                            height: font_metrics.ascent + font_metrics.descent,
                                        });
                                    }
                                };
                            for cluster in run.visual_clusters() {
                                let laid = cluster.text_range();
                                // A box's character takes the box's room on the line, and
                                // the box is drawn below.
                                if objects.is_box(laid.start) {
                                    finish(current.take(), &mut items);
                                    x += cluster.advance();
                                    continue;
                                }
                                let index = cluster.style().brush;
                                if current.as_ref().is_some_and(|c| c.0 != index) {
                                    finish(current.take(), &mut items);
                                }
                                let start_x = x;
                                x += cluster.advance();
                                // A cut line draws the clusters inside its window and no others.
                                if let Some((lo, hi)) = cut {
                                    let inside = if rtl {
                                        kept.is_some() || start_x >= lo - 0.01
                                    } else {
                                        !past && x <= hi + 0.01
                                    };
                                    if !inside {
                                        past = true;
                                        finish(current.take(), &mut items);
                                        continue;
                                    }
                                    kept = Some((kept.map_or(start_x, |k| k.0), x));
                                }
                                let range = objects.text_range(laid);
                                let at = range.start;
                                let base = baseline_of(index);
                                for (edges, b) in around.iter_mut().zip(&inline) {
                                    if b.range.contains(&at) {
                                        let [l, t, r, bottom] =
                                            edges.get_or_insert([start_x, f32::MAX, x, f32::MIN]);
                                        *l = l.min(start_x);
                                        *r = r.max(x);
                                        *t = t.min(base - font_metrics.ascent);
                                        *bottom = bottom.max(base + font_metrics.descent);
                                    }
                                }
                                let c = current
                                    .get_or_insert_with(|| (index, start_x, Vec::new(), 0.0));
                                let cluster_text = &text[range.clone()];
                                if cluster_text.chars().all(|c| {
                                    c.is_control() || is_bidi_control(c) || c == SOFT_HYPHEN
                                }) {
                                    match c.2.last_mut() {
                                        Some(last) => {
                                            last.advance += cluster.advance();
                                            c.3 += cluster.advance();
                                        }
                                        None => c.1 += cluster.advance(),
                                    }
                                    continue;
                                }
                                c.3 += cluster.advance();
                                let glyphs = &mut c.2;
                                let start = glyphs.len();
                                let local =
                                    range.start - line_range.start..range.end - line_range.start;
                                let mut drawn = 0.0;
                                for g in cluster.glyphs() {
                                    drawn += g.advance;
                                    glyphs.push(Glyph {
                                        id: g.id,
                                        text: local.clone(),
                                        advance: g.advance,
                                        x: g.x,
                                        y: g.y,
                                    });
                                }
                                // Justification and spacing widen the cluster, not its glyphs.
                                if glyphs.len() > start
                                    && let Some(last) = glyphs.last_mut()
                                {
                                    last.advance += cluster.advance() - drawn;
                                }
                                let lost = glyphs[start..].iter().any(|g| g.id == 0)
                                    && !cluster_text.chars().all(char::is_whitespace);
                                match (&mut gap, lost) {
                                    (Some((missed, at)), true) if *at == index => {
                                        missed.push_str(cluster_text)
                                    }
                                    (_, true) => {
                                        if let Some((missed, at)) = gap.take() {
                                            report(missing, missed, &spans[at], page_number);
                                        }
                                        gap = Some((cluster_text.to_owned(), index));
                                    }
                                    (_, false) => {
                                        if let Some((missed, at)) = gap.take() {
                                            report(missing, missed, &spans[at], page_number);
                                        }
                                    }
                                }
                            }
                            finish(current.take(), &mut items);
                            if let Some((missed, at)) = gap.take() {
                                report(missing, missed, &spans[at], page_number);
                            }
                        }
                        // Each inline box is drawn under the line's text, around the part of its
                        // text on this line. The side its text starts at is on the line its text
                        // starts on, and the other side on the line its text ends on.
                        let mut under = Vec::new();
                        for (edges, b) in around.iter().zip(&inline) {
                            let Some([l, t, r, bottom]) = *edges else {
                                continue;
                            };
                            let g = &b.geometry;
                            let starts = line_range.contains(&b.range.start);
                            let ends = b.range.end <= line_range.end;
                            let (first, last) = if b.rtl {
                                (ends, starts)
                            } else {
                                (starts, ends)
                            };
                            let left = if first {
                                l - g.padding[3] - g.border[3]
                            } else {
                                l
                            };
                            let right = if last {
                                r + g.padding[1] + g.border[1]
                            } else {
                                r
                            };
                            let top = t - g.padding[0] - g.border[0];
                            let height = bottom + g.padding[2] + g.border[2] - top;
                            let mut slice = g.clone();
                            slice.x = left;
                            slice.width = right - left;
                            under.extend(boxes::paint(
                                &slice,
                                top,
                                height,
                                [true, last, true, first],
                            ));
                        }
                        items.splice(0..0, under);
                        // Each inline-block box on the line is drawn at its place there, and the
                        // text in it no font has is reported on this page.
                        for item in line.items() {
                            let PositionedLayoutItem::InlineBox(b) = item else {
                                continue;
                            };
                            // A leader's characters line up from the content box's left edge,
                            // so the leaders of lines one above the other line up too.
                            if let Some(Some((fill, index))) = (b.id as usize)
                                .checked_sub(2 * inline.len() + atoms.len())
                                .and_then(|k| fills.get(k))
                                && fill.advance > 0.0
                            {
                                let start = left + (b.x / fill.advance).ceil() * fill.advance;
                                let count =
                                    ((left + b.x + b.width - start) / fill.advance + 0.001).floor();
                                if count >= 1.0 {
                                    items.push(fill.repeated(
                                        start,
                                        baseline_of(*index),
                                        spans[*index].color,
                                        count as usize,
                                    ));
                                }
                                continue;
                            }
                            let Some(&(_, atom)) = (b.id as usize)
                                .checked_sub(2 * inline.len())
                                .and_then(|k| atoms.get(k))
                            else {
                                continue;
                            };
                            let atom = &mut placed[atom];
                            let (dx, dy) =
                                (left + b.x, MARGIN + top + b.y - metrics.block_min_coord);
                            items.extend(
                                std::mem::take(&mut atom.items)
                                    .into_iter()
                                    .map(|item| shift(item, dx, dy)),
                            );
                            carry(missing, std::mem::take(&mut atom.missing), page_number);
                        }
                        let last = line_range.end.saturating_sub(SOFT_HYPHEN.len_utf8());
                        if cut.is_none()
                            && line_text.ends_with(SOFT_HYPHEN)
                            && let Some((_, index)) = runs.iter().find(|(r, _)| r.contains(&last))
                            && let Some((_, h)) = hyphens.iter().find(|(at, _)| at == index)
                        {
                            items.push(h.item(x, baseline_of(*index), spans[*index].color));
                        }
                        if let (Some((lo, hi)), Some((e, index))) = (cut, &ellipsis) {
                            let at = if rtl {
                                kept.map_or(hi, |(start, _)| start) - e.advance
                            } else {
                                kept.map_or(lo, |(_, end)| end)
                            };
                            items.push(e.item(at, baseline_of(*index), spans[*index].color));
                        }
                        if is_marker {
                            marker = Some(items);
                            break;
                        }
                        if let Some(drawn) = marker.take() {
                            items.extend(drawn.into_iter().map(|item| shift(item, 0.0, baseline)));
                        }
                        flow.page().items.extend(items);
                        i += 1;
                    }
                }
            }
        }
    }
}

/// Places the [`Block::Float`] `float` in `flow`, and draws there the box its atom in `placed`
/// was laid out as. Its missing characters go to `missing`, on the page it lands on.
fn place_float(placed: &mut [Placed], missing: &mut Vec<Missing>, flow: &mut Flow, float: &Block) {
    let &Block::Float {
        atom,
        x,
        width,
        right,
        clear,
    } = float
    else {
        return;
    };
    let placed = &mut placed[atom];
    let size = (placed.width, placed.height);
    let items = std::mem::take(&mut placed.items);
    let lost = std::mem::take(&mut placed.missing);
    let (left, top) = flow.float(size, (x, width), right, clear);
    let page_number = flow.pages.len() as u64;
    flow.page().items.extend(
        items
            .into_iter()
            .map(|item| shift(item, left, MARGIN + top)),
    );
    carry(missing, lost, page_number);
}

/// The left edge and width of each line of `shaped` beside the floats of `flow`: `kept` for
/// the lines before, and from there each line placed from the flow's next top in the content
/// box at `left`, `width` wide. A line the floats leave no room goes below them, as the
/// placing of the lines does.
fn beside(
    shaped: &Layout<usize>,
    flow: &Flow,
    kept: &[(f32, f32)],
    left: f32,
    width: f32,
) -> Vec<(f32, f32)> {
    let mut top = flow.next_top();
    let rest = shaped.lines().skip(kept.len()).map(|line| {
        let m = line.metrics();
        let height = m.block_max_coord - m.block_min_coord;
        top = flow.roomy(top, height, left, width);
        let bottom = top + height;
        let band = flow.band(top, bottom, left, width);
        top = bottom;
        band
    });
    kept.iter().copied().chain(rest).collect()
}

/// How tall each line of `shaped` is.
fn line_heights(shaped: &Layout<usize>) -> Vec<f32> {
    shaped
        .lines()
        .map(|line| {
            let m = line.metrics();
            m.block_max_coord - m.block_min_coord
        })
        .collect()
}

/// How many of the lines `heights` tall go on the last page before a break, or `None` when
/// they all fit. `room` is where the first line starts, how tall the page's content is and
/// whether the page is empty. A break leaves at least `orphans` lines before it and `widows`
/// after it. When it cannot, a paragraph on a page that is not empty starts on the next one,
/// and one at the top of a page breaks where the page ends.
fn kept(heights: &[f32], room: (f32, f32, bool), para: &Para) -> Option<usize> {
    let (mut y, limit, empty) = room;
    let mut fit = 0;
    // The same test as `Flow::place`, so the break falls where placing the lines puts it.
    while let Some(&height) = heights.get(fit) {
        if !(fit == 0 && empty) && y + height > limit + super::block::FIT {
            break;
        }
        y += height;
        fit += 1;
    }
    if fit == heights.len() {
        return None;
    }
    let at = fit.min(heights.len().saturating_sub(para.widows));
    Some(if at >= para.orphans.max(1) {
        at
    } else if empty {
        fit.max(1)
    } else {
        0
    })
}

/// The next block: the last one read ahead, or else the next one of `blocks`.
fn next_block(ahead: &mut Vec<Block>, blocks: &mut impl Iterator<Item = Block>) -> Option<Block> {
    ahead.pop().or_else(|| blocks.next())
}

/// Moves the rest of the box whose `Open` ends `group` onto it, up to and with its `Close`.
fn rest_of_box(
    group: &mut Vec<Block>,
    ahead: &mut Vec<Block>,
    blocks: &mut impl Iterator<Item = Block>,
) {
    let mut depth = 0;
    while let Some(block) = next_block(ahead, blocks) {
        let end = matches!(block, Block::Close) && depth == 0;
        match block {
            Block::Open(_) => depth += 1,
            Block::Close => depth -= 1,
            _ => {}
        }
        group.push(block);
        if end {
            break;
        }
    }
}

/// Moves onto `group` each box after it that a break is avoided before: a block box whose
/// `break-before` is `avoid`, or, when `after` says the box before has a `break-after` of
/// `avoid`, the next block box or paragraph. Puts back what it read past them. Returns the
/// bottom margin of the last box it moved and the index in `group` where that box starts, or
/// `None` when it moved none.
fn join(
    group: &mut Vec<Block>,
    mut after: bool,
    ahead: &mut Vec<Block>,
    blocks: &mut impl Iterator<Item = Block>,
) -> Option<(f32, usize)> {
    let mut bottom = None;
    loop {
        let mut between = Vec::new();
        let found = loop {
            match next_block(ahead, blocks) {
                Some(b @ (Block::Tag(_) | Block::String { .. } | Block::Target(_))) => {
                    between.push(b);
                }
                other => break other,
            }
        };
        let joins = match &found {
            Some(Block::Open(g)) => g.breaks[0].is_none() && (after || g.joined[0]),
            Some(Block::Text { marker: false, .. } | Block::Image { .. }) => after,
            _ => false,
        };
        if !joins {
            ahead.extend(found);
            ahead.extend(between.into_iter().rev());
            return bottom;
        }
        group.append(&mut between);
        let start = group.len();
        match found {
            Some(Block::Open(g)) => {
                after = g.joined[1];
                bottom = Some((g.margin[2], start));
                group.push(Block::Open(g));
                rest_of_box(group, ahead, blocks);
            }
            Some(block) => {
                after = false;
                bottom = Some((0.0, start));
                group.push(block);
            }
            None => return bottom,
        }
    }
}

/// Narrows by `by` an `inline-block` box's own box and each block in it whose width fills its
/// containing block, from the outside in, so a box with a `width` of its own keeps it and
/// everything in it.
pub(super) fn narrow(blocks: &mut [Block], by: f32) {
    // Whether each open box narrowed, innermost last.
    let mut narrowed: Vec<bool> = Vec::new();
    for block in blocks {
        let outer = narrowed.last().copied().unwrap_or(true);
        match block {
            Block::Open(g) => {
                let narrows = outer && g.fill;
                if narrows {
                    g.width -= by;
                }
                narrowed.push(narrows);
            }
            Block::Close => {
                narrowed.pop();
            }
            Block::Text {
                width,
                marker: false,
                ..
            } if outer => *width -= by,
            Block::Flex(flex) if outer => flex.width -= by,
            Block::Table(table) if outer => table.width -= by,
            _ => {}
        }
    }
}

/// Adds each of `lost` to `missing` on `page`, once.
pub(super) fn carry(missing: &mut Vec<Missing>, lost: Vec<Missing>, page: u64) {
    for lost in lost {
        let entry = Missing { page, ..lost };
        if !missing.contains(&entry) {
            missing.push(entry);
        }
    }
}

const SOFT_HYPHEN: char = '\u{ad}';

/// U+FFFC OBJECT REPLACEMENT CHARACTER, the character `parley` lays each inline box out on.
const OBJECT: char = '\u{fffc}';

/// A box `width` wide with no height, on the baseline: a side of an inline box, or a leader.
/// Its index is set when its character is put in the text.
fn flat(id: u64, width: f32) -> InlineBox {
    InlineBox {
        id,
        index: 0,
        width,
        height: 0.0,
        baseline: None,
        vertical_align: VerticalAlign::BASELINE,
    }
}

/// Where the boxes of a text block are in the text `parley` lays out. That text is the
/// block's own, with an [`OBJECT`] for each box before the character at the box's byte
/// offset. A U+FFFC in the block's own text is not a box's, and `parley` draws it as text.
#[derive(Debug, Default, PartialEq)]
struct Objects {
    /// The byte offset in the block's text of each box, in order.
    offsets: Vec<usize>,
    /// The byte offset of each box's character in the laid out text, in the same order.
    at: Vec<usize>,
}

impl Objects {
    /// `text` with a character for each of `boxes`, which come in the order of their byte
    /// offsets, and where those characters are. Sets each box's index to its character's.
    /// `text` itself is returned when there is no box.
    fn insert<'t, 'b>(
        text: &'t str,
        boxes: impl ExactSizeIterator<Item = (usize, &'b mut InlineBox)>,
    ) -> (Cow<'t, str>, Objects) {
        if boxes.len() == 0 {
            return (Cow::Borrowed(text), Objects::default());
        }
        let mut laid = String::with_capacity(text.len() + boxes.len() * OBJECT.len_utf8());
        let mut objects = Objects {
            offsets: Vec::with_capacity(boxes.len()),
            at: Vec::with_capacity(boxes.len()),
        };
        let mut from = 0;
        for (offset, inline_box) in boxes {
            laid.push_str(&text[from..offset]);
            from = offset;
            inline_box.index = laid.len();
            objects.offsets.push(offset);
            objects.at.push(laid.len());
            laid.push(OBJECT);
        }
        laid.push_str(&text[from..]);
        (Cow::Owned(laid), objects)
    }

    /// Whether byte `laid` of the laid out text starts a box's character.
    fn is_box(&self, laid: usize) -> bool {
        self.at.binary_search(&laid).is_ok()
    }

    /// The byte offset in the block's text of byte `laid` of the laid out text. A box's
    /// character is at the box's offset.
    fn text(&self, laid: usize) -> usize {
        laid - OBJECT.len_utf8() * self.at.partition_point(|&at| at < laid)
    }

    /// The range of the block's text that the range `laid` of the laid out text covers.
    fn text_range(&self, laid: Range<usize>) -> Range<usize> {
        self.text(laid.start)..self.text(laid.end)
    }

    /// The range of the laid out text that the block's text `range` is. The box characters at
    /// its two ends are left out, and those inside it are in it.
    fn inside(&self, range: &Range<usize>) -> Range<usize> {
        let up_to = self.offsets.partition_point(|&o| o <= range.start);
        let before = self.offsets.partition_point(|&o| o < range.end);
        let len = OBJECT.len_utf8();
        range.start + len * up_to..(range.end + len * before).max(range.start + len * up_to)
    }
}

/// `span`'s text style as `parley` properties, with `index` as its brush.
fn properties(span: &Span, index: usize) -> Vec<StyleProperty<'_, usize>> {
    let chain: Vec<FontFamilyName<'_>> = span
        .chain
        .iter()
        .map(|name| FontFamilyName::Named(Cow::Borrowed(name.as_str())))
        .collect();
    let mut out = vec![
        StyleProperty::FontFamily(FontFamily::List(Cow::Owned(chain))),
        StyleProperty::FontSize(span.size),
        StyleProperty::FontWeight(FontWeight::new(span.weight)),
    ];
    if span.italic {
        out.push(StyleProperty::FontStyle(FontStyle::Italic));
    }
    if span.letter_spacing != 0.0 {
        out.push(StyleProperty::LetterSpacing(span.letter_spacing));
    }
    if span.word_spacing != 0.0 {
        out.push(StyleProperty::WordSpacing(span.word_spacing));
    }
    if let Some(features) = &span.features {
        out.push(StyleProperty::FontFeatures(FontFeatures::Source(
            Cow::Borrowed(features.as_str()),
        )));
    }
    if span.align != VerticalAlign::BASELINE {
        out.push(StyleProperty::VerticalAlign(span.align));
    }
    out.push(StyleProperty::LineHeight(span.line_height));
    out.push(StyleProperty::TextWrapMode(span.wrap));
    out.push(StyleProperty::Brush(index));
    out
}

/// Pushes `span`'s text style onto `range` of the text, with `index` as its brush.
fn push_span(
    builder: &mut RangedBuilder<'_, usize>,
    span: &Span,
    index: usize,
    range: Range<usize>,
) {
    for property in properties(span, index) {
        builder.push(property, range.clone());
    }
}

const ELLIPSIS: &str = "\u{2026}";

/// The text drawn beside a line's text: the hyphen of a line broken at a soft hyphen, the
/// ellipsis of a line cut at its box, or the character a `leader()` repeats. Its text, face,
/// size, descent, glyphs and their whole advance.
struct Mark {
    text: String,
    face: usize,
    size: f32,
    descent: f32,
    glyphs: Vec<Glyph>,
    advance: f32,
}

impl Mark {
    /// The mark drawn with its pen at `x` on the baseline `y`.
    fn item(&self, x: f32, y: f32, color: Color) -> Item {
        self.repeated(x, y, color, 1)
    }

    /// The mark drawn `count` times one after another, the first with its pen at `x` on the
    /// baseline `y`.
    fn repeated(&self, x: f32, y: f32, color: Color, count: usize) -> Item {
        let len = self.text.len();
        Item::Text {
            face: self.face,
            size: self.size,
            descent: self.descent,
            x,
            y,
            color,
            glyphs: (0..count)
                .flat_map(|i| {
                    self.glyphs.iter().map(move |g| Glyph {
                        text: g.text.start + i * len..g.text.end + i * len,
                        ..g.clone()
                    })
                })
                .collect(),
            text: self.text.repeat(count),
        }
    }
}

/// `text` in `span`, shaped through its font chain with the face of its first character.
fn mark(
    lcx: &mut LayoutContext<usize>,
    fonts: &mut Fonts,
    span: &Span,
    index: usize,
    text: &str,
) -> Option<Mark> {
    let mut builder = lcx.ranged_builder(&mut fonts.context, text, 1.0, false);
    push_span(&mut builder, span, index, 0..text.len());
    let mut shaped = builder.build(text);
    shaped.break_all_lines(None);
    let line = shaped.lines().next()?;
    let run = line.runs().next()?;
    let face = fonts.face_index(run.font().data.data())?;
    let glyphs: Vec<Glyph> = run
        .visual_clusters()
        .flat_map(|cluster| {
            let text = cluster.text_range();
            cluster.glyphs().map(move |g| Glyph {
                id: g.id,
                text: text.clone(),
                advance: g.advance,
                x: g.x,
                y: g.y,
            })
        })
        .collect();
    if glyphs.is_empty() {
        return None;
    }
    let text = text[..glyphs.iter().map(|g| g.text.end).max().unwrap_or(0)].to_owned();
    Some(Mark {
        advance: glyphs.iter().map(|g| g.advance).sum(),
        text,
        face,
        size: run.font_size(),
        descent: run.font_metrics().descent,
        glyphs,
    })
}

/// Breaks `shaped`, the block's `text` with the box characters `objects` names, into lines
/// `width` wide, or as wide as `bands` gives a line beside a float, and aligns them. A line
/// that ends at a soft hyphen is broken again `hyphen` narrower, and is aligned in that width,
/// so the hyphen drawn after it stays in the box. The lines before the one narrowed do not
/// change, so each pass narrows a later line.
fn break_lines(
    shaped: &mut Layout<usize>,
    text: &str,
    objects: &Objects,
    width: f32,
    bands: &[(f32, f32)],
    hyphen: f32,
) {
    let mut narrow: Vec<usize> = Vec::new();
    loop {
        let mut breaker = shaped.break_lines();
        // Lines kept from a wider page may be wider than `width`, and no line may be wider
        // than the layout. Each line is aligned in its own width.
        let widest = bands.iter().map(|b| b.1).fold(width, f32::max);
        breaker.state_mut().set_layout_max_advance(widest);
        let mut line = 0;
        loop {
            let room = bands.get(line).map_or(width, |b| b.1);
            let max = if narrow.contains(&line) {
                room - hyphen
            } else {
                room
            };
            breaker.state_mut().set_line_max_advance(max);
            match breaker.break_next() {
                None => break,
                Some(YieldData::LineBreak(_)) => line += 1,
                Some(_) => {}
            }
        }
        breaker.finish();
        let next = shaped.lines().enumerate().find(|(i, l)| {
            !narrow.contains(i) && text[objects.text_range(l.text_range())].ends_with(SOFT_HYPHEN)
        });
        match next {
            Some((i, _)) if hyphen > 0.0 => narrow.push(i),
            _ => return,
        }
    }
}

/// `item` moved right by `dx` and down by `dy`.
pub(super) fn shift(mut item: Item, dx: f32, dy: f32) -> Item {
    match &mut item {
        Item::Text { x, y, .. } | Item::Image { x, y, .. } | Item::Link { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        Item::Path { path, paint, .. } => {
            boxes::shift(path, dx, dy);
            match paint {
                Paint::Color(_) => {}
                Paint::Linear { x1, y1, x2, y2, .. } => {
                    *x1 += dx;
                    *y1 += dy;
                    *x2 += dx;
                    *y2 += dy;
                }
                Paint::Radial { cx: x, cy: y, .. } | Paint::Tiles { x, y, .. } => {
                    *x += dx;
                    *y += dy;
                }
            }
        }
        Item::Begin {
            clip, transform, ..
        } => {
            if let Some(clip) = clip {
                boxes::shift(clip, dx, dy);
            }
            if let Some(m) = transform {
                *m = super::transform::shift(*m, dx, dy);
            }
        }
        Item::Here { y, .. } => *y += dy,
        Item::End | Item::Tag(_) | Item::Untag => {}
    }
    item
}

/// Adds `text` to the missing list, once per chain and page.
fn report(missing: &mut Vec<Missing>, text: String, span: &Span, page: u64) {
    let entry = Missing {
        text,
        fonts: span.chain.clone(),
        page,
    };
    if !missing.contains(&entry) {
        missing.push(entry);
    }
}
