//! Reading and merging existing PDFs on the host (`rule:core-classes/pdf-reader-and-merge`):
//! the page count, the metadata, the attachments and a page's text, merging with page lists, and
//! the refusals every job shares, and the decompression bound each job decodes under
//! (`rule:core-classes/decompression-bound`).

use nvs_pdf::merge::Part;
use nvs_pdf::read::{Bound, Info, Reading};
use nvs_pdf::{Asset, Document, Error, Instant, Options, Standard, render};

fn read(data: Vec<u8>) -> Result<Info, Error> {
    nvs_pdf::read::read(data, Bound::default()).map(|(_, info)| info)
}

fn open(data: Vec<u8>) -> Result<Reading, Error> {
    nvs_pdf::read::read(data, Bound::default()).map(|(file, _)| file)
}

/// The text of `pages` of `data`, through a reading opened for this call alone.
fn text(data: Vec<u8>, pages: &[u64]) -> Result<Vec<String>, Error> {
    nvs_pdf::read::text(&open(data)?, pages, Bound::default())
}

fn merge(parts: Vec<Part>) -> Result<Vec<u8>, Error> {
    nvs_pdf::merge::merge(parts, Bound::default())
}

fn rendered(html: &str, options: Options) -> Vec<u8> {
    render(&Document {
        html: html.to_owned(),
        options,
        ..Document::default()
    })
    .unwrap()
    .data
}

/// A document of `pages` pages, each with one heading naming its number.
fn numbered(pages: u64) -> Vec<u8> {
    let body: String = (1..=pages)
        .map(|n| format!("<h1 style=\"break-before: page\">Shop page {n}</h1>"))
        .collect();
    rendered(&body, Options::default())
}

const INVOICE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
<rsm:CrossIndustryInvoice \
xmlns:rsm=\"urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100\" \
xmlns:ram=\"urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100\">\
<rsm:ExchangedDocumentContext><ram:GuidelineSpecifiedDocumentContextParameter>\
<ram:ID>urn:cen.eu:en16931:2017</ram:ID>\
</ram:GuidelineSpecifiedDocumentContextParameter></rsm:ExchangedDocumentContext>\
<rsm:ExchangedDocument><ram:ID>Shop-1</ram:ID><ram:TypeCode>380</ram:TypeCode>\
</rsm:ExchangedDocument></rsm:CrossIndustryInvoice>";

#[test]
fn the_text_of_a_render_reads_back_in_its_lines() {
    let data = rendered(
        "<p>Invoice from Shop</p><p>Total: 42.00 EUR</p>",
        Options::default(),
    );
    let pages = text(data, &[1]).unwrap();
    assert_eq!(pages, ["Invoice from Shop\nTotal: 42.00 EUR"]);
}

#[test]
fn text_reads_the_file_its_reading_holds() {
    // The source bytes move into the reading, so every later call reads the reading's copy.
    let shop = open(numbered(3)).unwrap();
    let blog = open(rendered("<p>Blog post</p>", Options::default())).unwrap();
    let page =
        |file: &Reading, page: u64| nvs_pdf::read::text(file, &[page], Bound::default()).unwrap();
    assert_eq!(page(&shop, 3), ["Shop page 3"]);
    assert_eq!(page(&blog, 1), ["Blog post"]);
    assert_eq!(page(&shop, 1), ["Shop page 1"]);
    assert_eq!(
        nvs_pdf::read::text(&shop, &[2, 2], Bound::default()).unwrap(),
        ["Shop page 2", "Shop page 2"]
    );
    let Err(Error::Invalid(message)) = nvs_pdf::read::text(&blog, &[2], Bound::default()) else {
        panic!("a page past the blog's one page was read");
    };
    assert!(message.contains("1 page"), "{message}");
}

#[test]
fn read_counts_pages_and_returns_metadata() {
    let data = rendered(
        "<html><head><title>Shop invoice</title><meta name=\"author\" content=\"Shop\">\
         </head><body><p>One</p><p style=\"break-before: page\">Two</p></body></html>",
        Options::default(),
    );
    let info = read(data).unwrap();
    assert_eq!(info.page_count, 2);
    assert_eq!(info.metadata.title.as_deref(), Some("Shop invoice"));
    assert_eq!(info.metadata.author.as_deref(), Some("Shop"));
    assert!(info.attachments.is_empty());
    assert_eq!(info.invoice_xml, None);
}

#[test]
fn read_returns_the_factur_x_xml() {
    let data = rendered(
        "<html lang=\"en\"><head><title>Shop</title></head><body><p>Invoice</p></body></html>",
        Options {
            standard: Some(Standard::PdfA3b),
            invoice_xml: Some(INVOICE.to_owned()),
            created: Some(Instant {
                seconds: 1_767_225_600,
                nanos: 0,
            }),
            ..Options::default()
        },
    );
    let info = read(data).unwrap();
    assert_eq!(info.attachments.len(), 1);
    assert_eq!(info.attachments[0].0, "factur-x.xml");
    assert_eq!(info.invoice_xml.as_deref(), Some(INVOICE));
}

#[test]
fn merge_selects_repeats_and_reorders_pages() {
    let merged = merge(vec![
        Part {
            data: numbered(3),
            pages: Some(vec![3, 1]),
        },
        Part {
            data: numbered(2),
            pages: None,
        },
        Part {
            data: numbered(1),
            pages: Some(vec![1, 1]),
        },
    ])
    .unwrap();
    assert_eq!(read(merged.clone()).unwrap().page_count, 6);
    let pages = text(merged.clone(), &[1, 2, 3, 4, 5, 6]).unwrap();
    assert_eq!(
        pages,
        [
            "Shop page 3",
            "Shop page 1",
            "Shop page 1",
            "Shop page 2",
            "Shop page 1",
            "Shop page 1"
        ]
    );
    let again = merge(vec![
        Part {
            data: numbered(3),
            pages: Some(vec![3, 1]),
        },
        Part {
            data: numbered(2),
            pages: None,
        },
        Part {
            data: numbered(1),
            pages: Some(vec![1, 1]),
        },
    ])
    .unwrap();
    assert_eq!(merged, again, "two merges of equal parts are byte-equal");
}

#[test]
fn a_page_outside_its_document_names_the_count() {
    let Err(Error::Invalid(message)) = merge(vec![Part {
        data: numbered(2),
        pages: Some(vec![3]),
    }]) else {
        panic!("page 3 of 2 merged");
    };
    assert!(message.contains("2 pages"), "{message}");
    let Err(Error::Invalid(message)) = text(numbered(1), &[0]) else {
        panic!("page 0 was read");
    };
    assert!(message.contains("1 page"), "{message}");
}

fn with_assets(html: &str, assets: Vec<(&str, Vec<u8>)>) -> Result<Vec<u8>, Error> {
    render(&Document {
        html: html.to_owned(),
        assets: assets
            .into_iter()
            .map(|(name, data)| Asset {
                name: name.to_owned(),
                data,
            })
            .collect(),
        ..Document::default()
    })
    .map(|rendered| rendered.data)
}

#[test]
fn a_pdf_page_in_an_img_is_drawn_as_its_own_content() {
    let data = with_assets(
        "<p>Before</p><img src=\"terms.pdf#page=2\" style=\"width: 100pt\"><p>After</p>",
        vec![("terms.pdf", numbered(3))],
    )
    .unwrap();
    let pages = text(data.clone(), &[1]).unwrap();
    assert_eq!(pages, ["Before\nShop page 2\nAfter"]);
    let Err(Error::Invalid(message)) = with_assets(
        "<img src=\"terms.pdf#page=4\">",
        vec![("terms.pdf", numbered(3))],
    ) else {
        panic!("page 4 of 3 was placed");
    };
    assert!(
        message.contains("terms.pdf") && message.contains("3 pages"),
        "{message}"
    );
}

#[test]
fn a_pdf_letterhead_is_under_every_page() {
    let letterhead = rendered("<p>Shop letterhead</p>", Options::default());
    let data = with_assets(
        "<style>@page { background-image: url(letterhead.pdf) }</style>\
         <p>One</p><p style=\"break-before: page\">Two</p>",
        vec![("letterhead.pdf", letterhead)],
    )
    .unwrap();
    let pages = text(data.clone(), &[1, 2]).unwrap();
    assert_eq!(pages, ["Shop letterhead\nOne", "Shop letterhead\nTwo"]);
    let forms = data
        .windows(b"/Subtype/Form".len())
        .filter(|w| *w == b"/Subtype/Form")
        .count();
    assert_eq!(forms, 1, "the letterhead is one form XObject");
}

/// A one-page PDF built by hand whose only font is a CID font with no `ToUnicode` map, encoded
/// with the predefined CMap `encoding` over the collection `ordering`, and whose page shows the
/// hexadecimal codes `codes`.
fn cid_pdf(encoding: &str, ordering: &str, codes: &str) -> Vec<u8> {
    let content = format!("BT /F1 24 Tf 72 700 Td <{codes}> Tj ET");
    pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /ShopSans /Encoding /{encoding} \
             /DescendantFonts [6 0 R] >>"
        ),
        format!(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /ShopSans \
             /CIDSystemInfo << /Registry (Adobe) /Ordering ({ordering}) /Supplement 0 >> \
             /FontDescriptor 7 0 R >>"
        ),
        "<< /Type /FontDescriptor /FontName /ShopSans /Flags 4 /FontBBox [0 0 1000 1000] \
         /ItalicAngle 0 /Ascent 880 /Descent -120 /CapHeight 700 /StemV 80 >>"
            .to_owned(),
    ])
}

/// A PDF of `objects`, numbered from 1. The first is the catalog.
fn pdf_of(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", at + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A one-page PDF whose page shows one text in each of `fonts` CID fonts, which all state the widths
/// `widths`.
fn wide_pdf(fonts: usize, widths: &str) -> Vec<u8> {
    let content: String = (0..fonts)
        .map(|at| format!("BT /F{at} 12 Tf 10 10 Td <0041> Tj ET "))
        .collect();
    let named: String = (0..fonts)
        .map(|at| format!("/F{at} {} 0 R ", at + 7))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << {named}>> >> /Contents 4 0 R >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        format!(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /ShopSans \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 0 >> \
             /FontDescriptor 6 0 R {widths} >>"
        ),
        "<< /Type /FontDescriptor /FontName /ShopSans /Flags 4 /FontBBox [0 0 1000 1000] \
         /ItalicAngle 0 /Ascent 880 /Descent -120 /CapHeight 700 /StemV 80 >>"
            .to_owned(),
    ];
    // Each has its own name, because the interpreter keeps fonts of the same bytes as one.
    objects.extend((0..fonts).map(|at| {
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /ShopSans{at} /Encoding /UniJIS-UTF16-H \
             /DescendantFonts [5 0 R] >>"
        )
    }));
    pdf_of(&objects)
}

/// A range of widths past the largest CID ends there, and the widths of all fonts of a page come
/// out of the page's allowance.
#[test]
fn a_fonts_width_ranges_end_at_the_page_allowance() {
    let bound = Bound {
        max_bytes: 4 << 20,
        max_ratio: 1000,
    };
    let read = |data: Vec<u8>| {
        let (file, _) = nvs_pdf::read::read(data, bound).unwrap();
        nvs_pdf::read::text(&file, &[1], bound)
    };
    for widths in ["/W [0 2147483647 500]", "/W2 [0 2147483647 -500 250 800]"] {
        assert_eq!(read(wide_pdf(1, widths)).unwrap(), ["A"], "{widths}");
        match read(wide_pdf(40, widths)) {
            Err(Error::Parse(message)) => {
                assert!(message.contains("One page of the PDF"), "{message}");
            }
            other => panic!("40 fonts with {widths} gave {other:?}"),
        }
    }
}

/// A predictor whose row has no bytes, or more than memory has, fails the stream and not the read.
#[test]
fn a_predictor_with_an_impossible_row_ends_no_read() {
    let plain = b"BT /F 12 Tf 10 10 Td (Shop) Tj ET";
    // One stored deflate block in a zlib stream, in hexadecimal.
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in plain {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    let len = u16::try_from(plain.len()).unwrap();
    let mut packed = vec![0x78, 0x01, 0x01];
    packed.extend(len.to_le_bytes());
    packed.extend((!len).to_le_bytes());
    packed.extend(plain);
    packed.extend((b << 16 | a).to_be_bytes());
    let hex: String = packed.iter().map(|byte| format!("{byte:02x}")).collect();
    let read = |params: &str| {
        text(
            pdf_of(&[
                "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
                 /Resources << /Font << /F << /Type /Font /Subtype /Type1 \
                 /BaseFont /Helvetica >> >> >> >>"
                    .to_owned(),
                format!(
                    "<< /Length {} /Filter [/ASCIIHexDecode /FlateDecode] \
                     /DecodeParms [null << {params} >>] >>\nstream\n{hex}>\nendstream",
                    hex.len() + 1
                ),
            ]),
            &[1],
        )
        .unwrap()
    };
    assert_eq!(read(""), ["Shop"]);
    // A row of 32 bytes. Its 256 bits do not fit a `u8`, where they were a row of none.
    assert_eq!(
        read("/Predictor 2 /Colors 32 /BitsPerComponent 8"),
        ["Shop"]
    );
    for params in [
        "/Predictor 2 /Colors 0",
        "/Predictor 2 /Columns 0",
        "/Predictor 12 /Colors 0",
        "/Predictor 12 /Colors 255 /BitsPerComponent 16 /Columns 2147483647",
    ] {
        assert_eq!(read(params), [""], "{params}");
    }
}

/// Nodes of the page tree and of the `EmbeddedFiles` tree that each list the next node twice are
/// walked once each. Walked at every mention, 10 levels give 1,024 pages and 1,024 files.
#[test]
fn a_tree_whose_nodes_share_their_kids_is_walked_once() {
    let levels = 10;
    let (pages, files) = (2, 2 + levels + 1);
    let mut objects = vec![format!(
        "<< /Type /Catalog /Pages {pages} 0 R /Names << /EmbeddedFiles {files} 0 R >> >>"
    )];
    for next in pages + 1..=pages + levels {
        objects.push(format!(
            "<< /Type /Pages /Kids [{next} 0 R {next} 0 R] /Count 1 >>"
        ));
    }
    // The last node lists its page once.
    let leaf = files + levels + 3;
    objects.push(format!("<< /Type /Pages /Kids [{leaf} 0 R] /Count 1 >>"));
    for next in files + 1..=files + levels {
        objects.push(format!("<< /Kids [{next} 0 R {next} 0 R] >>"));
    }
    let spec = files + levels + 1;
    objects.push(format!("<< /Names [(terms.txt) {spec} 0 R] >>"));
    objects.push(format!(
        "<< /Type /Filespec /F (terms.txt) /EF << /F {} 0 R >> >>",
        spec + 1
    ));
    objects.push("<< /Type /EmbeddedFile /Length 5 >>\nstream\nterms\nendstream".to_owned());
    objects.push("<< /Type /Page /MediaBox [0 0 612 792] >>".to_owned());
    let info = read(pdf_of(&objects)).unwrap();
    assert_eq!(info.page_count, 1);
    assert_eq!(
        info.attachments,
        [("terms.txt".to_owned(), b"terms".to_vec())]
    );
}

/// A page that draws the first of `levels` forms, each of which draws the next one twice. The last
/// one draws nothing.
fn doubling_forms(levels: usize) -> Vec<u8> {
    let stream = |entries: &str, content: &str| {
        format!(
            "<< {entries} /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
    };
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /XObject << /X 5 0 R >> >> >>"
            .to_owned(),
        stream("", "/X Do"),
    ];
    for level in 0..levels {
        let entries = format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 9 9] \
             /Resources << /XObject << /X {} 0 R >> >>",
            level + 6
        );
        objects.push(stream(&entries, "/X Do /X Do"));
    }
    objects.push(stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9]", "n"));
    pdf_of(&objects)
}

/// Forms that each draw the next one twice are 2^40 draws at 40 levels. The page's allowance ends
/// them, a second read gives the same error, and a page of few draws is read.
#[test]
fn forms_that_double_their_draws_end_at_the_page_allowance() {
    let bound = Bound {
        max_bytes: 1 << 20,
        max_ratio: 1000,
    };
    let (file, _) = nvs_pdf::read::read(doubling_forms(40), bound).unwrap();
    for _ in 0..2 {
        match nvs_pdf::read::text(&file, &[1], bound) {
            Err(Error::Parse(message)) => {
                assert!(message.contains("One page of the PDF"), "{message}");
                assert!(message.contains("`[limits] max_decompressed`"), "{message}");
            }
            other => panic!("the doubling forms gave {other:?}"),
        }
    }
    let (file, _) = nvs_pdf::read::read(doubling_forms(4), bound).unwrap();
    nvs_pdf::read::text(&file, &[1], bound).unwrap();
}

/// Each page of one call has its own allowance, and one whose content is past the bound gives the
/// error again at the next read, where the decoded content is already kept.
#[test]
fn a_page_past_the_bound_throws_at_each_read() {
    let data = rendered(&"<p>Shop invoice line</p>".repeat(200), Options::default());
    let file = open(data).unwrap();
    let bound = Bound {
        max_bytes: 2000,
        max_ratio: 1000,
    };
    let read = || nvs_pdf::read::text(&file, &[1], bound);
    assert!(matches!(read(), Err(Error::Parse(_))));
    assert_eq!(read(), read());
}

/// A broken entry of the cross-reference table changes nothing about the entries read before it.
#[test]
fn a_broken_table_entry_leaves_the_other_pages_as_they_were() {
    let page = |content: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content} 0 R \
             /Resources << /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>"
        )
    };
    let shows = |text: &str| {
        let content = format!("BT /F 12 Tf 10 10 Td ({text}) Tj ET");
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
    };
    let mut data = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
        page(5),
        page(6),
        shows("Shop"),
        shows("Blog"),
    ]);
    // The entry of object 6, the second page's content, leads to the file's header.
    let table = data.windows(5).position(|at| at == b"xref\n").unwrap();
    let entry = table + b"xref\n0 7\n".len() + 6 * 20;
    data[entry..entry + 10].copy_from_slice(b"0000000000");
    // An older copy of object 5 at the end of the file, which only a scan of the file finds.
    let old = format!("5 0 obj\n{}\nendobj\n", shows("Old"));
    data.extend_from_slice(old.as_bytes());
    let file = open(data).unwrap();
    let read = |page| nvs_pdf::read::text(&file, &[page], Bound::default()).unwrap();
    let first = read(1);
    assert_eq!(first[0], "Shop");
    assert_eq!(read(2)[0], "Blog");
    assert_eq!(read(1), first);
}

/// Two object streams that the table puts inside each other give no object, and the read ends. An
/// object in an ordinary object stream of the same file is read.
#[test]
fn object_streams_inside_each_other_give_no_object() {
    let page = "3 0 << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R \
                /Resources << /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>";
    let content = "BT /F 12 Tf 10 10 Td (Shop) Tj ET";
    let mut data = b"%PDF-1.7\n".to_vec();
    let mut add = |number: u32, object: String| {
        let offset = data.len();
        data.extend_from_slice(format!("{number} 0 obj\n{object}\nendobj\n").as_bytes());
        // A row of the table: kind 1, the offset in the file, and generation 0.
        format!("01{offset:04x}00")
    };
    let catalog = add(1, "<< /Type /Catalog /Pages 2 0 R >>".to_owned());
    let pages = add(
        2,
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
    );
    let holder = add(
        5,
        format!(
            "<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n{page}\nendstream",
            page.len()
        ),
    );
    let shows = add(
        6,
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    );
    // A row of kind 2 names the object stream and the index in it. Object 3 is in stream 5, and
    // object 4 is in stream 7. Stream 7 is in stream 8, and stream 8 is in stream 7.
    let rows = [
        "00000000", &catalog, &pages, "02000500", "02000700", &holder, &shows, "02000800",
        "02000700",
    ]
    .concat();
    let table = data.len();
    data.extend_from_slice(
        format!(
            "9 0 obj\n<< /Type /XRef /Size 9 /W [1 2 1] /Root 1 0 R /Filter /ASCIIHexDecode \
             /Length {} >>\nstream\n{rows}>\nendstream\nendobj\nstartxref\n{table}\n%%EOF\n",
            rows.len() + 1
        )
        .as_bytes(),
    );
    assert_eq!(read(data.clone()).unwrap().page_count, 1);
    assert_eq!(text(data, &[1]).unwrap(), ["Shop"]);
}

/// A page tree far deeper than any writer makes ends at the depth bound and not at the stack's end.
#[test]
fn a_page_tree_of_many_levels_ends_at_its_bound() {
    let levels = 20_000;
    let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_owned()];
    for level in 0..levels {
        objects.push(format!(
            "<< /Type /Pages /Kids [{} 0 R] /Count 1 >>",
            level + 3
        ));
    }
    objects.push("<< /Type /Page /MediaBox [0 0 612 792] >>".to_owned());
    assert_eq!(read(pdf_of(&objects)).unwrap().page_count, 0);
}

#[test]
fn a_predefined_cmap_gives_unicode_text() {
    // `UniGB-UCS2-H` maps UCS-2 codes to Adobe-GB1 CIDs, and `Adobe-GB1-UCS2` maps them back.
    let chinese = cid_pdf("UniGB-UCS2-H", "GB1", "4E2D6587");
    assert_eq!(text(chinese, &[1]).unwrap(), ["\u{4e2d}\u{6587}"]);
    // `90ms-RKSJ-H` is Shift JIS: 0x82A0 is あ and 0x82A2 is い.
    let japanese = cid_pdf("90ms-RKSJ-H", "Japan1", "82A082A2");
    assert_eq!(text(japanese, &[1]).unwrap(), ["\u{3042}\u{3044}"]);
}

#[test]
fn an_encrypted_source_throws_in_merge_read_and_text() {
    let locked = rendered(
        "<p>Shop</p>",
        Options {
            password: Some("Shop-secret".to_owned()),
            ..Options::default()
        },
    );
    let refused = |result: Result<(), Error>| match result {
        Err(Error::Parse(message)) => assert!(message.contains("encrypted"), "{message}"),
        other => panic!("an encrypted source gave {other:?}"),
    };
    refused(read(locked.clone()).map(drop));
    refused(text(locked.clone(), &[1]).map(drop));
    refused(
        merge(vec![Part {
            data: locked.clone(),
            pages: None,
        }])
        .map(drop),
    );
    refused(with_assets("<img src=\"locked.pdf\">", vec![("locked.pdf", locked)]).map(drop));
    let Err(Error::Parse(_)) = read(b"not a PDF".to_vec()) else {
        panic!("bytes that are not a PDF were read");
    };
}

#[test]
fn a_stream_past_the_decompression_bound_throws() {
    let data = rendered(&"<p>Shop invoice line</p>".repeat(200), Options::default());
    let ceiling = Bound {
        max_bytes: 100,
        max_ratio: 1000,
    };
    let ratio = Bound {
        max_bytes: 64 << 20,
        max_ratio: 1,
    };
    for (bound, key) in [
        (ceiling, "`[limits] max_decompressed`"),
        (ratio, "`[limits] max_decompression_ratio`"),
    ] {
        let jobs = [
            nvs_pdf::read::read(data.clone(), bound)
                .and_then(|(file, _)| nvs_pdf::read::text(&file, &[1], bound))
                .map(drop),
            nvs_pdf::merge::merge(
                vec![Part {
                    data: data.clone(),
                    pages: None,
                }],
                bound,
            )
            .map(drop)
            .map_err(|err| match err {
                // A page is copied compressed, so a file with no object stream merges.
                Error::Parse(_) => err,
                other => panic!("merge gave {other:?}"),
            }),
        ];
        let Err(Error::Parse(message)) = &jobs[0] else {
            panic!("text under {bound:?} gave {:?}", jobs[0]);
        };
        assert!(message.contains(key), "{message}");
        if let Err(Error::Parse(message)) = &jobs[1] {
            assert!(message.contains(key), "{message}");
        }
    }
    text(data, &[1]).unwrap();
}

/// A one-page PDF with two attachments: `scan`, whose stream has the dictionary entries `filters` and
/// the content `data`, and then `notes.txt`, which has no filter.
fn attached_pdf(filters: &str, data: &str) -> Vec<u8> {
    pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names \
         [(scan) 4 0 R (notes.txt) 6 0 R] >> >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_owned(),
        "<< /Type /Filespec /F (scan) /EF << /F 5 0 R >> >>".to_owned(),
        format!(
            "<< /Length {} {filters} >>\nstream\n{data}\nendstream",
            data.len()
        ),
        "<< /Type /Filespec /F (notes.txt) /EF << /F 7 0 R >> >>".to_owned(),
        "<< /Length 4 >>\nstream\nShop\nendstream".to_owned(),
    ])
}

/// The file states the width of a fax image itself, so two bytes could make any number of pixels.
/// The component decodes no image: such an attachment is left out, and the others are read.
#[test]
fn an_attachment_with_an_image_filter_makes_no_pixels() {
    let data = attached_pdf(
        "/Filter [/ASCIIHexDecode /CCITTFaxDecode] \
         /DecodeParms [null << /K -1 /Columns 1000000 /Rows 8 >>]",
        "FFFF>",
    );
    let sizes: Vec<_> = read(data)
        .unwrap()
        .attachments
        .into_iter()
        .map(|(name, bytes)| (name, bytes.len()))
        .collect();
    assert_eq!(sizes, [("notes.txt".to_owned(), 4)]);
}

/// Each run-length filter here gives at most 64 bytes per byte, and the two together 1,680 per byte
/// in the file. The ratio compares with the file, so the second filter does not get it again.
#[test]
fn a_chain_of_filters_has_the_ratio_once() {
    // Eight runs of 128 bytes 0x81, one byte 0x80 and the end marker 0x80. Decoded once, that is
    // 512 runs and an end marker.
    let runs = format!("{}008080>", "8181".repeat(8));
    let chain = |filters: &str| {
        read(attached_pdf(
            &format!("/Filter [/ASCIIHexDecode {filters}]"),
            &runs,
        ))
    };
    let once = chain("/RunLengthDecode").unwrap();
    let (name, bytes) = &once.attachments[0];
    assert_eq!((name.as_str(), bytes.len()), ("scan", 1025));
    match chain("/RunLengthDecode /RunLengthDecode") {
        Err(Error::Parse(message)) => assert!(
            message.contains("`[limits] max_decompression_ratio`"),
            "{message}"
        ),
        other => panic!("two filters past the ratio gave {other:?}"),
    }
}

#[test]
fn an_attachment_past_the_decompression_bound_throws() {
    let padding = format!("<!-- {} -->", "Shop ".repeat(20_000));
    let invoice = INVOICE.replacen(
        "<rsm:ExchangedDocument>",
        &(padding + "<rsm:ExchangedDocument>"),
        1,
    );
    let data = rendered(
        "<html lang=\"en\"><head><title>Shop</title></head><p>Invoice</p></html>",
        Options {
            standard: Some(Standard::PdfA3b),
            invoice_xml: Some(invoice.clone()),
            created: Some(Instant {
                seconds: 1_767_225_600,
                nanos: 0,
            }),
            ..Options::default()
        },
    );
    let bound = Bound {
        max_bytes: 50_000,
        max_ratio: 1000,
    };
    match nvs_pdf::read::read(data.clone(), bound) {
        Err(Error::Parse(message)) => {
            assert!(message.contains("50000 bytes"), "{message}");
            assert!(message.contains("`[limits] max_decompressed`"), "{message}");
        }
        other => panic!("an attachment past the bound gave {other:?}"),
    }
    assert_eq!(
        read(data).unwrap().invoice_xml.as_deref(),
        Some(invoice.as_str())
    );
}

/// The writer decodes a placed page's content stream to copy it, so a render runs under its
/// options' bound until the file is written, through both passes.
#[test]
fn a_placed_pdf_past_the_decompression_bound_throws() {
    let placed = rendered(&"<p>Shop invoice line</p>".repeat(2000), Options::default());
    let document = |bound: Bound| Document {
        html: "<img src=\"lines.pdf\">".to_owned(),
        assets: vec![Asset {
            name: "lines.pdf".to_owned(),
            data: placed.clone(),
        }],
        options: Options {
            bound,
            ..Options::default()
        },
    };
    let ceiling = Bound {
        max_bytes: 1000,
        max_ratio: 1000,
    };
    let ratio = Bound {
        max_bytes: 64 << 20,
        max_ratio: 2,
    };
    for (bound, key) in [
        (ceiling, "`[limits] max_decompressed`"),
        (ratio, "`[limits] max_decompression_ratio`"),
    ] {
        let whole = render(&document(bound)).map(drop);
        let passes = nvs_pdf::first(&document(bound), &nvs_pdf::Heights::default())
            .and_then(|(kept, facts)| {
                let pages = vec![nvs_pdf::Markup::default(); facts.pages.len()];
                nvs_pdf::second(kept, &pages)
            })
            .map(drop);
        for result in [whole, passes] {
            let Err(Error::Parse(message)) = &result else {
                panic!("a placed PDF under {bound:?} gave {result:?}");
            };
            assert!(message.contains(key), "{message}");
        }
    }
    render(&document(Bound::default())).unwrap();
}
