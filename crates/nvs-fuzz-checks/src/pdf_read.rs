use nvs_pdf::read::{Bound, read, text};

/// The decompression bound each input is read under. It is far below the shipped one, so a small
/// input can reach both halves of it.
pub(crate) const BOUND: Bound = Bound {
    max_bytes: 1 << 20,
    max_ratio: 100,
};

/// How many pages of an input have their text read.
const PAGES: u64 = 4;

/// `Novis\Pdf\Reader` must not panic on any bytes, and a PDF it opens must hold these properties.
/// Each one is something an attacker could use:
///
/// - The attachments together are at most the byte limit. Past it, they are a decompression bomb.
/// - The document has no more pages than its bytes can list, also after decompression. A page tree
///   whose nodes share their kids could otherwise double the pages at each level.
/// - The invoice XML is the content of one of the attachments. A program that checks the
///   attachments and then books the invoice must see the same bytes.
/// - A page past the count gives an error.
/// - A second read of a page gives the same text.
///
/// The input is the file.
pub fn pdf_read(data: &[u8]) {
    let Ok((file, info)) = read(data.to_vec(), BOUND) else {
        return;
    };
    let held: usize = info.attachments.iter().map(|(_, bytes)| bytes.len()).sum();
    assert!(
        held as u64 <= BOUND.max_bytes,
        "the attachments hold {held} bytes under a limit of {}",
        BOUND.max_bytes
    );
    let listed = (data.len() as u64).saturating_mul(BOUND.max_ratio);
    assert!(
        info.page_count <= listed,
        "{} pages from {} bytes",
        info.page_count,
        data.len()
    );
    if let Some(xml) = &info.invoice_xml {
        assert!(
            info.attachments
                .iter()
                .any(|(_, bytes)| bytes == xml.as_bytes()),
            "the invoice XML is no attachment"
        );
    }
    assert!(
        text(&file, &[info.page_count + 1], BOUND).is_err(),
        "a page past the last one has text"
    );
    for page in 1..=info.page_count.min(PAGES) {
        let read = || text(&file, &[page], BOUND);
        assert_eq!(read(), read(), "page {page} reads differently again");
    }
}
