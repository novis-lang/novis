use crate::reader::Reader;
use alloc::vec;
use alloc::vec::Vec;

pub(crate) fn decode(data: &[u8]) -> Option<Vec<u8>> {
    // Novis: what a broken stream produced before its error counts too.
    let mut decoded = vec![];
    let whole = decode_impl(data, &mut decoded);
    if !crate::bound::produced(decoded.len()) {
        return None;
    }
    whole.map(|()| decoded)
}

fn decode_impl(data: &[u8], decoded: &mut Vec<u8>) -> Option<()> {
    let mut reader = Reader::new(data);
    let limit = crate::bound::cap(data.len()).0;

    loop {
        if decoded.len() > limit {
            crate::bound::passed(decoded.len(), data.len());
            return None;
        }
        let length = reader.read_byte()?;

        match length {
            128 => break,
            0..=127 => {
                // PDFBOX-3990, just abort early if stream is invalid.
                let Some(bytes) = reader.read_bytes(length as usize + 1) else {
                    break;
                };

                decoded.extend(bytes);
            }
            _ => {
                let length = 257 - length as usize;
                decoded.extend([reader.read_byte()?].repeat(length));
            }
        }
    }

    Some(())
}

#[cfg(test)]
mod tests {
    use crate::filter::run_length::decode;

    #[test]
    fn run_length() {
        let input = vec![4, 10, 11, 12, 13, 14, 253, 3, 128];
        assert_eq!(
            decode(&input).unwrap(),
            vec![10, 11, 12, 13, 14, 3, 3, 3, 3]
        );
    }
}
