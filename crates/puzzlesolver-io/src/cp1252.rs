//! Exact Windows-1252 (CP1252) <-> UTF-8 conversion tables.
//!
//! Undefined bytes in 0x80..=0x9F (0x81, 0x8D, 0x8F, 0x90, 0x9D) map 1:1 to their
//! Unicode C1 control code points so decoding is lossless for arbitrary byte inputs.

const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', // 0x80 EURO SIGN
    '\u{0081}', // 0x81 (undefined)
    '\u{201A}', // 0x82 SINGLE LOW-9 QUOTATION MARK
    '\u{0192}', // 0x83 LATIN SMALL LETTER F WITH HOOK
    '\u{201E}', // 0x84 DOUBLE LOW-9 QUOTATION MARK
    '\u{2026}', // 0x85 HORIZONTAL ELLIPSIS
    '\u{2020}', // 0x86 DAGGER
    '\u{2021}', // 0x87 DOUBLE DAGGER
    '\u{02C6}', // 0x88 MODIFIER LETTER CIRCUMFLEX ACCENT
    '\u{2030}', // 0x89 PER MILLE SIGN
    '\u{0160}', // 0x8A LATIN CAPITAL LETTER S WITH CARON
    '\u{2039}', // 0x8B SINGLE LEFT-POINTING ANGLE QUOTATION MARK
    '\u{0152}', // 0x8C LATIN CAPITAL LIGATURE OE
    '\u{008D}', // 0x8D (undefined)
    '\u{017D}', // 0x8E LATIN CAPITAL LETTER Z WITH CARON
    '\u{008F}', // 0x8F (undefined)
    '\u{0090}', // 0x90 (undefined)
    '\u{2018}', // 0x91 LEFT SINGLE QUOTATION MARK
    '\u{2019}', // 0x92 RIGHT SINGLE QUOTATION MARK
    '\u{201C}', // 0x93 LEFT DOUBLE QUOTATION MARK
    '\u{201D}', // 0x94 RIGHT DOUBLE QUOTATION MARK
    '\u{2022}', // 0x95 BULLET
    '\u{2013}', // 0x96 EN DASH
    '\u{2014}', // 0x97 EM DASH
    '\u{02DC}', // 0x98 SMALL TILDE
    '\u{2122}', // 0x99 TRADE MARK SIGN
    '\u{0161}', // 0x9A LATIN SMALL LETTER S WITH CARON
    '\u{203A}', // 0x9B SINGLE RIGHT-POINTING ANGLE QUOTATION MARK
    '\u{0153}', // 0x9C LATIN SMALL LIGATURE OE
    '\u{009D}', // 0x9D (undefined)
    '\u{017E}', // 0x9E LATIN SMALL LETTER Z WITH CARON
    '\u{0178}', // 0x9F LATIN CAPITAL LETTER Y WITH DIAERESIS
];

/// Decode a Windows-1252 byte slice into a UTF-8 `String`.
pub fn decode_cp1252(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else if b < 0xA0 {
            out.push(CP1252_HIGH[(b - 0x80) as usize]);
        } else {
            // 0xA0..=0xFF match Unicode Latin-1 Supplement identically (incl. 0xA0 NBSP).
            out.push(b as char);
        }
    }
    out
}

/// Encode a UTF-8 string into Windows-1252 bytes.
/// Characters outside Windows-1252 are replaced with `b'?'` unless strict checking is needed.
pub fn encode_cp1252(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for ch in s.chars() {
        out.push(char_to_cp1252(ch).unwrap_or(b'?'));
    }
    out
}

/// Try to encode a UTF-8 string into Windows-1252 bytes, returning the first unmappable char.
pub fn encode_cp1252_strict(s: &str) -> Result<Vec<u8>, char> {
    let mut out = Vec::with_capacity(s.len());
    for ch in s.chars() {
        out.push(char_to_cp1252(ch).ok_or(ch)?);
    }
    Ok(out)
}

#[inline]
fn char_to_cp1252(ch: char) -> Option<u8> {
    let cp = ch as u32;
    if cp < 0x80 || (0xA0..=0xFF).contains(&cp) {
        return Some(cp as u8);
    }
    for (i, &mapped) in CP1252_HIGH.iter().enumerate() {
        if mapped == ch {
            return Some(0x80 + i as u8);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_all_256_bytes() {
        let all: Vec<u8> = (0..=255).collect();
        let decoded = decode_cp1252(&all);
        let reencoded = encode_cp1252_strict(&decoded).expect("all 256 bytes should roundtrip");
        assert_eq!(reencoded, all);
    }

    #[test]
    fn decodes_nbsp_and_accented_dutch() {
        let raw = b"Memory used 25\xa0780 - \xe9\xe9n - \xa9 2000 - \x80";
        assert_eq!(
            decode_cp1252(raw),
            "Memory used 25\u{00A0}780 - één - © 2000 - €"
        );
    }
}
