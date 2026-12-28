//! An `<img>` and an inline `<svg>` are replaced boxes: inline in their line, floated, or blocks
//! of their own, sized by their style within its least and greatest sizes, and turned by a
//! JPEG's EXIF orientation (`rule:core-classes/pdf-css-subset`).

use nvs_pdf::layout::{self, Item, Laid};
use nvs_pdf::{Asset, Document, Error, Options, assets, css, fonts, parse, render};
use skrifa::MetadataProvider;

fn lay_with(html: &str, list: &[Asset]) -> Laid {
    let dom = parse::parse(html);
    let assets = assets::Assets::new(list);
    let styles = css::cascade(&dom, html, &assets);
    let fonts = fonts::Fonts::new(&styles.font_faces, &assets).unwrap();
    layout::layout(&dom, &styles, &assets, fonts).unwrap()
}

/// A 2 by 2 PNG, opaque blue.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[0, 0, 255, 255].repeat(4))
            .unwrap();
    }
    out
}

fn tile() -> [Asset; 1] {
    [Asset {
        name: "tile.png".to_owned(),
        data: png(),
    }]
}

fn lay(html: &str) -> Laid {
    lay_with(html, &tile())
}

/// Each image on page `page`: its left, top, width and height.
fn images(laid: &Laid, page: usize) -> Vec<[f32; 4]> {
    laid.pages[page]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Image {
                x,
                y,
                width,
                height,
                ..
            } => Some([*x, *y, *width, *height]),
            _ => None,
        })
        .collect()
}

/// Each word on page `page`: its text, its left end, its right end and its baseline. A word's
/// ends are where the pen is at its first glyph and after its last.
fn words(laid: &Laid, page: usize) -> Vec<(String, f32, f32, f32)> {
    let mut out = Vec::new();
    for item in &laid.pages[page].items {
        let Item::Text {
            x, y, glyphs, text, ..
        } = item
        else {
            continue;
        };
        let mut pen = *x;
        let mut current: Option<(String, f32, f32)> = None;
        // Glyphs of one cluster share its text, which the word takes once.
        let mut last = usize::MAX..usize::MAX;
        for g in glyphs {
            let piece = &text[g.text.clone()];
            if piece.trim().is_empty() {
                if let Some((word, left, right)) = current.take() {
                    out.push((word, left, right, *y));
                }
            } else {
                let (word, _, right) = current.get_or_insert((String::new(), pen, pen));
                if g.text != last {
                    word.push_str(piece);
                }
                *right = pen + g.advance;
            }
            last = g.text.clone();
            pen += g.advance;
        }
        if let Some((word, left, right)) = current {
            out.push((word, left, right, *y));
        }
    }
    out
}

fn word(laid: &Laid, page: usize, text: &str) -> (String, f32, f32, f32) {
    words(laid, page)
        .into_iter()
        .find(|w| w.0.contains(text))
        .unwrap_or_else(|| panic!("no `{text}` in {:?}", words(laid, page)))
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn an_img_in_a_paragraph_sits_on_the_line_between_its_words() {
    let laid = lay(
        "<p>Shop <img src='tile.png' style='width: 20pt; height: 10pt' alt='Logo'> \
         example</p>",
    );
    let [[x, y, width, height]] = images(&laid, 0)[..] else {
        panic!("{:?}", images(&laid, 0));
    };
    assert!(
        close(width, 20.0) && close(height, 10.0),
        "{width} {height}"
    );
    let shop = word(&laid, 0, "Shop");
    let example = word(&laid, 0, "example");
    // The three are on one line, in source order, and the picture's bottom is on the baseline.
    assert!(close(shop.3, example.3), "{shop:?} {example:?}");
    assert!(
        shop.2 <= x + 0.01 && x + width <= example.1 + 0.01,
        "{shop:?} {x} {example:?}"
    );
    assert!(close(y + height, shop.3), "{y} {height} {shop:?}");
    // The picture keeps its figure tag around it.
    let items = &laid.pages[0].items;
    let at = items
        .iter()
        .position(|i| matches!(i, Item::Image { .. }))
        .unwrap();
    assert!(
        items[..at].iter().rev().any(|i| matches!(
            i,
            Item::Tag(layout::Role::Figure(Some(alt))) if alt == "Logo"
        )),
        "{:?}",
        &items[..at]
    );
}

#[test]
fn vertical_align_middle_centres_an_img_on_the_line() {
    let at = |align: &str| {
        let laid = lay(&format!(
            "<p style='font-size: 10pt'>Shop <img src='tile.png' \
             style='width: 40pt; height: 40pt; vertical-align: {align}'> example</p>"
        ));
        let [[_, y, _, height]] = images(&laid, 0)[..] else {
            panic!("{:?}", images(&laid, 0));
        };
        (y, height, word(&laid, 0, "Shop").3)
    };
    let (y, height, baseline) = at("baseline");
    assert!(close(y + height, baseline), "{y} {height} {baseline}");
    // `middle` puts the picture's centre half the x-height, about 2.5pt, above the baseline.
    let (y, height, baseline) = at("middle");
    let centre = y + height / 2.0;
    assert!(
        centre < baseline && (baseline - centre - 2.5).abs() < 1.5,
        "{centre} {baseline}"
    );
}

#[test]
fn a_floated_img_inside_a_link_wraps_the_text_beside_it() {
    let text = "lorem ipsum dolor sit amet ".repeat(40);
    let laid = lay(&format!(
        "<p style='font-size: 10pt'><a href='https://example.com/'><img src='tile.png' \
         style='float: left; width: 60pt; height: 60pt'></a>{text}</p>"
    ));
    let [[x, y, width, height]] = images(&laid, 0)[..] else {
        panic!("{:?}", images(&laid, 0));
    };
    assert!(close(width, 60.0) && close(height, 60.0));
    let all = words(&laid, 0);
    // Lines beside the picture start to its right, and lines below it at its left edge.
    let beside: Vec<_> = all.iter().filter(|w| w.3 < y + height).collect();
    let below: Vec<_> = all.iter().filter(|w| w.3 > y + height + 12.0).collect();
    assert!(!beside.is_empty() && !below.is_empty(), "{all:?}");
    assert!(beside.iter().all(|w| w.1 >= x + width - 0.01), "{beside:?}");
    assert!(below.iter().any(|w| close(w.1, x)), "{below:?}");
}

#[test]
fn display_block_makes_an_img_its_own_block() {
    let laid = lay(
        "<p>Shop <img src='tile.png' style='display: block; width: 20pt; height: 10pt'> \
         example</p>",
    );
    let [[_, y, _, height]] = images(&laid, 0)[..] else {
        panic!("{:?}", images(&laid, 0));
    };
    // The text before the picture is above it, and the text after it is below it.
    assert!(word(&laid, 0, "Shop").3 < y, "{:?}", words(&laid, 0));
    assert!(
        word(&laid, 0, "example").3 > y + height,
        "{:?}",
        words(&laid, 0)
    );
}

#[test]
fn max_width_max_height_and_a_percent_height_limit_an_img() {
    let size = |css: &str| {
        let laid = lay(&format!(
            "<style>@page {{ size: 300pt 200pt; margin: 0 }}</style>\
             <body style='margin: 0'><img src='tile.png' style='{css}'></body>"
        ));
        let [[_, _, width, height]] = images(&laid, 0)[..] else {
            panic!("{css}: {:?}", images(&laid, 0));
        };
        (width, height)
    };
    let is = |css: &str, want: (f32, f32)| {
        let got = size(css);
        assert!(
            close(got.0, want.0) && close(got.1, want.1),
            "{css}: {got:?}"
        );
    };
    // The picture is square, and a limit on one side keeps it square.
    is("width: 200pt; max-width: 100pt", (100.0, 100.0));
    is("width: 80pt; max-height: 40pt", (40.0, 40.0));
    is("min-width: 30pt", (30.0, 30.0));
    is("min-height: 24pt; max-width: 12pt", (12.0, 24.0));
    // With both sizes given, each limit applies to its own side.
    is("width: 80pt; height: 20pt; max-width: 50pt", (50.0, 20.0));
    // A percent height counts against the page's content height of 200pt.
    is("height: 10%", (20.0, 20.0));
    is("height: 150pt; max-height: 25%", (50.0, 50.0));
}

#[test]
fn an_img_taller_than_the_page_moves_whole_to_the_next_page_and_shrinks_to_fit() {
    let laid = lay("<style>@page { size: 200pt 200pt; margin: 10pt }</style>\
         <body style='margin: 0'><p>Shop</p>\
         <p><img src='tile.png' style='width: 100pt; height: 400pt'></p></body>");
    assert!(laid.pages.len() >= 2, "{} pages", laid.pages.len());
    assert!(images(&laid, 0).is_empty(), "{:?}", images(&laid, 0));
    assert!(!words(&laid, 0).is_empty());
    let [[_, y, width, height]] = images(&laid, 1)[..] else {
        panic!("{:?}", images(&laid, 1));
    };
    // The picture keeps its aspect ratio at the page's content height of 180pt.
    assert!(
        close(height, 180.0) && close(width, 45.0),
        "{width} {height}"
    );
    assert!(y >= 10.0 - 0.01 && y + height <= 200.0 + 0.01, "{y}");
}

/// A grey JPEG `width` by `height` pixels, every pixel the same, with an EXIF segment that gives
/// `orientation` when there is one. Each 8 by 8 block is coded as a zero DC difference and an
/// end of block, each a one-bit Huffman code of `0`.
fn jpeg(width: u16, height: u16, orientation: Option<u16>) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    let mut segment = |marker: u8, body: &[u8]| {
        out.extend([0xff, marker]);
        out.extend(u16::try_from(body.len() + 2).unwrap().to_be_bytes());
        out.extend(body);
    };
    if let Some(turn) = orientation {
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01".to_vec();
        exif.extend([0x01, 0x12, 0x00, 0x03, 0, 0, 0, 1]);
        exif.extend(turn.to_be_bytes());
        exif.extend([0, 0, 0, 0, 0, 0]);
        segment(0xe1, &exif);
    }
    let mut dqt = vec![0];
    dqt.extend([1; 64]);
    segment(0xdb, &dqt);
    let mut sof = vec![8];
    sof.extend(height.to_be_bytes());
    sof.extend(width.to_be_bytes());
    sof.extend([1, 1, 0x11, 0]);
    segment(0xc0, &sof);
    for class in [0x00, 0x10] {
        let mut dht = vec![class, 1];
        dht.extend([0; 15]);
        dht.push(0);
        segment(0xc4, &dht);
    }
    segment(0xda, &[1, 1, 0x00, 0, 63, 0]);
    let blocks = usize::from(width.div_ceil(8)) * usize::from(height.div_ceil(8));
    let bits = 2 * blocks;
    let mut data = vec![0u8; bits.div_ceil(8)];
    // The bits after the last block are padded with ones.
    if bits % 8 != 0 {
        *data.last_mut().unwrap() = 0xff >> (bits % 8);
    }
    out.extend(data);
    out.extend([0xff, 0xd9]);
    out
}

/// A black PNG `width` by `height` pixels, one bit each, so a large one is a small file.
fn black_png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::One);
    let mut writer = encoder.write_header().unwrap();
    let row = usize::try_from(width.div_ceil(8)).unwrap();
    writer
        .write_image_data(&vec![0; row * usize::try_from(height).unwrap()])
        .unwrap();
    writer.finish().unwrap();
    out
}

/// The error of a render of `html` with `files` under the pixel cap `cap`, which is `None` for
/// the shipped one. The render must fail.
fn over_the_cap(html: &str, files: &[(&str, Vec<u8>)], cap: Option<u64>) -> String {
    let out = render(&Document {
        html: html.to_owned(),
        assets: files
            .iter()
            .map(|(name, data)| Asset {
                name: (*name).to_owned(),
                data: data.clone(),
            })
            .collect(),
        options: Options {
            max_pixels: cap,
            ..Options::default()
        },
    });
    match out {
        Err(Error::Parse(why)) => why,
        Err(other) => panic!("{html}: {other:?}"),
        Ok(_) => panic!("{html}: the render drew an image over the cap"),
    }
}

/// 5,000 by 5,100 pixels are 25,500,000, over the shipped cap of 25,165,824.
const OVER: &str = "is 5000x5100, which is 25500000 pixels, over the cap of 25165824 pixels that \
                    `[image] max_pixels` sets";

#[test]
fn an_image_over_the_pixel_cap_is_refused_before_it_is_decoded() {
    let big = black_png(5000, 5100);
    for html in [
        "<img src='big.png'>",
        "<p style='background-image: url(big.png)'>Shop</p>",
    ] {
        let why = over_the_cap(html, &[("big.png", big.clone())], None);
        assert_eq!(why, format!("`big.png` {OVER}"));
    }
    // The cap itself is allowed, and one pixel less than the image is not.
    let html = "<img src='tile.png'>";
    let document = |cap| Document {
        html: html.to_owned(),
        assets: tile().to_vec(),
        options: Options {
            max_pixels: Some(cap),
            ..Options::default()
        },
    };
    render(&document(4)).unwrap();
    assert!(matches!(render(&document(3)), Err(Error::Parse(_))));
}

/// A filter in an SVG draws through `resvg`, which decodes a JPEG too, so each JPEG inside an
/// SVG is held to the cap. An `<img>` copies a JPEG compressed.
#[test]
fn an_image_inside_an_svg_meets_the_pixel_cap() {
    let svg = |href: &str| {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'>\
             <image href='{href}' width='10' height='10'/></svg>"
        )
    };
    let uri = |mime: &str, data: &[u8]| {
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD.encode(data);
        format!("data:{mime};base64,{data}")
    };
    let big = black_png(5000, 5100);
    let photo = jpeg(5000, 5100, None);
    let inside = |name: &str| format!("an image in `{name}` {OVER}");

    let files = [("big.png", big.clone())];
    assert_eq!(over_the_cap(&svg("big.png"), &files, None), inside("<svg>"));
    for (mime, data) in [("image/png", &big), ("image/jpeg", &photo)] {
        let drawing = svg(&uri(mime, data));
        let nested = svg(&uri("image/svg+xml", drawing.as_bytes()));
        for (html, name, file) in [
            (drawing.as_str(), "<svg>", ""),
            (nested.as_str(), "<svg>", ""),
            ("<img src='a.svg'>", "a.svg", drawing.as_str()),
        ] {
            let files = [("a.svg", file.as_bytes().to_vec())];
            assert_eq!(over_the_cap(html, &files, None), inside(name), "{mime}");
        }
    }
    render(&Document {
        html: "<img src='photo.jpg'>".to_owned(),
        assets: vec![Asset {
            name: "photo.jpg".to_owned(),
            data: photo,
        }],
        ..Document::default()
    })
    .unwrap();
}

#[test]
fn an_svg_compressed_with_gzip_inside_an_svg_is_refused() {
    let why = over_the_cap(
        "<svg width='10' height='10'><image href='a.svgz' width='10' height='10'/></svg>",
        &[("a.svgz", vec![0x1f, 0x8b, 8, 0])],
        None,
    );
    assert!(why.contains("`<svg>`") && why.contains("SVGZ"), "{why}");
}

/// A GIF states a screen and a WebP a canvas, and the first frame of either states its own size.
#[test]
fn a_frame_larger_than_its_image_meets_the_pixel_cap() {
    let mut gif = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut gif, 1, 1, &[0, 0, 0, 255, 255, 255]).unwrap();
        encoder
            .write_frame(&gif::Frame {
                width: 100,
                height: 50,
                buffer: vec![0u8; 5000].into(),
                ..gif::Frame::default()
            })
            .unwrap();
    }
    // The canvas is one pixel, and the header of the lossy frame says 100 by 50.
    let mut webp = b"RIFF\x2c\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\0\0\0\0\0\0VP8 \x0a\0\0\0".to_vec();
    webp.extend([0x10, 0, 0, 0x9d, 0x01, 0x2a, 100, 0, 50, 0]);
    let size = u32::try_from(webp.len() - 8).unwrap();
    webp[4..8].copy_from_slice(&size.to_le_bytes());
    for (name, data) in [("a.gif", gif), ("a.webp", webp)] {
        assert_eq!(
            over_the_cap(&format!("<img src='{name}'>"), &[(name, data)], Some(1000)),
            format!(
                "`{name}` is 100x50, which is 5000 pixels, over the cap of 1000 pixels that \
                 `[image] max_pixels` sets"
            )
        );
    }
}

/// `font` with an `sbix` table whose one strike draws `picture`, a PNG, for `letter`.
fn with_bitmap(font: &[u8], letter: char, picture: &[u8]) -> Vec<u8> {
    let word = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]);
    let long = |at: usize| {
        usize::try_from(u32::from_be_bytes(font[at..at + 4].try_into().unwrap())).unwrap()
    };
    let mut tables: Vec<([u8; 4], Vec<u8>)> = (0..usize::from(word(4)))
        .map(|index| 12 + 16 * index)
        .map(|at| {
            let start = long(at + 8);
            (
                font[at..at + 4].try_into().unwrap(),
                font[start..start + long(at + 12)].to_vec(),
            )
        })
        .collect();
    let glyphs = tables
        .iter()
        .find(|(tag, _)| tag == b"maxp")
        .map(|(_, data)| u32::from(u16::from_be_bytes([data[4], data[5]])))
        .unwrap();
    let parsed = skrifa::FontRef::new(font).unwrap();
    let chosen = parsed.charmap().map(letter).unwrap().to_u32();
    // The table's header, then a strike: its size, one offset per glyph and one more, and the
    // picture after its 8 bytes of origin and type.
    let mut sbix = vec![0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, 12, 0, 20, 0, 72];
    let first = 4 + 4 * (glyphs + 1);
    let length = 8 + u32::try_from(picture.len()).unwrap();
    for glyph in 0..=glyphs {
        let at = first + if glyph > chosen { length } else { 0 };
        sbix.extend(at.to_be_bytes());
    }
    sbix.extend(b"\0\0\0\0png ");
    sbix.extend(picture);
    tables.push((*b"sbix", sbix));
    tables.sort_by_key(|(tag, _)| *tag);

    let mut out = font[..4].to_vec();
    out.extend(u16::try_from(tables.len()).unwrap().to_be_bytes());
    out.extend([0; 6]);
    let mut at = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend(tag);
        out.extend([0; 4]);
        out.extend(u32::try_from(at).unwrap().to_be_bytes());
        out.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
        body.extend(data);
        body.resize(body.len().next_multiple_of(4), 0);
        at = 12 + 16 * tables.len() + body.len();
    }
    out.extend(body);
    out
}

#[test]
fn a_picture_of_a_font_meets_the_pixel_cap() {
    let font = with_bitmap(
        fonts::face(fonts::Family::Sans, false, false),
        'S',
        &black_png(100, 50),
    );
    let html = |text: &str| {
        format!(
            "<style>@font-face {{ font-family: Brand; src: url(brand.ttf) }}</style>\
             <p style='font-family: Brand'>{text}</p>"
        )
    };
    let files = [("brand.ttf", font.clone())];
    assert_eq!(
        over_the_cap(&html("Shop"), &files, Some(4999)),
        "a glyph of a font in the document is 100x50, which is 5000 pixels, over the cap of 4999 \
         pixels that `[image] max_pixels` sets"
    );
    // The picture fits a cap of its size, and a text that does not use it needs no room for it.
    for (text, cap) in [("Shop", 5000), ("hop", 1)] {
        render(&Document {
            html: html(text),
            assets: vec![Asset {
                name: "brand.ttf".to_owned(),
                data: font.clone(),
            }],
            options: Options {
                max_pixels: Some(cap),
                ..Options::default()
            },
        })
        .unwrap();
    }
}

#[test]
fn a_jpeg_with_an_exif_orientation_is_drawn_turned() {
    let size = |orientation: Option<u16>| {
        let assets = [Asset {
            name: "photo.jpg".to_owned(),
            data: jpeg(16, 8, orientation),
        }];
        let html = "<img src='photo.jpg'>";
        let laid = lay_with(html, &assets);
        let [[_, _, width, height]] = images(&laid, 0)[..] else {
            panic!("{:?}", images(&laid, 0));
        };
        // The file writes, with its picture turned.
        render(&Document {
            html: html.to_owned(),
            assets: assets.to_vec(),
            ..Document::default()
        })
        .unwrap();
        (width, height)
    };
    // 16 by 8 pixels is 12pt by 6pt.
    assert_eq!(size(None), (12.0, 6.0));
    assert_eq!(size(Some(1)), (12.0, 6.0));
    assert_eq!(size(Some(3)), (12.0, 6.0));
    // Orientations 5 to 8 turn the picture a quarter turn, so its width and height swap.
    assert_eq!(size(Some(6)), (6.0, 12.0));
    assert_eq!(size(Some(8)), (6.0, 12.0));
}
