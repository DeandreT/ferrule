//! Wire character encodings for ANSI X12 byte serialization.

use crate::EdiFormatError;

const ISO_8859_1: &str = "ISO-8859-1";

/// Character encoding used when serializing X12 output to wire bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum X12OutputEncoding {
    /// UTF-8 (default), matching `to_string*` entrypoints.
    #[default]
    Utf8,
    /// Strict ISO-8859-1 (Latin-1): encodes `U+0000..=U+00FF` directly and
    /// fails with [`EdiFormatError::UnencodableCharacter`] on any character
    /// above `U+00FF`.
    Iso8859_1Strict,
    /// Lossy ISO-8859-1 (Latin-1): encodes `U+0000..=U+00FF` directly and maps
    /// any character above `U+00FF` to `?` (`0x3F`).
    Iso8859_1Replacement,
    /// ISO-8859-1 with `.NET` code-page `28591` best-fit fallback: encodes
    /// `U+0000..=U+00FF` directly, maps the 295 BMP best-fit characters to
    /// their single Latin-1/ASCII bytes, maps other BMP characters to `?`, and
    /// maps non-BMP characters (UTF-16 surrogate pairs) to `??`.
    Iso8859_1BestFit28591,
}

pub(crate) fn encode_x12_bytes(
    text: &str,
    encoding: X12OutputEncoding,
    maximum_bytes: Option<usize>,
) -> Result<Vec<u8>, EdiFormatError> {
    match encoding {
        X12OutputEncoding::Utf8 => copy_bytes(text, maximum_bytes),
        _ if text.is_ascii() => copy_bytes(text, maximum_bytes),
        X12OutputEncoding::Iso8859_1Strict => {
            let mut len = 0usize;
            for character in text.chars() {
                if u32::from(character) > 0xFF {
                    return Err(EdiFormatError::UnencodableCharacter {
                        encoding: ISO_8859_1,
                        character,
                    });
                }
                len += 1;
            }
            check_maximum_bytes(len, maximum_bytes)?;
            let mut out = Vec::with_capacity(len);
            for character in text.chars() {
                out.push(character as u8);
            }
            Ok(out)
        }
        X12OutputEncoding::Iso8859_1Replacement => {
            let len = text.chars().count();
            check_maximum_bytes(len, maximum_bytes)?;
            let mut out = Vec::with_capacity(len);
            for character in text.chars() {
                out.push(u8::try_from(character).unwrap_or(b'?'));
            }
            Ok(out)
        }
        X12OutputEncoding::Iso8859_1BestFit28591 => {
            let len: usize = text.chars().map(char::len_utf16).sum();
            check_maximum_bytes(len, maximum_bytes)?;
            let mut out = Vec::with_capacity(len);
            for character in text.chars() {
                if let Ok(byte) = u8::try_from(character) {
                    out.push(byte);
                } else if let Ok(unit) = u16::try_from(u32::from(character)) {
                    out.push(best_fit_28591_bmp(unit));
                } else {
                    out.extend_from_slice(b"??");
                }
            }
            Ok(out)
        }
    }
}

fn check_maximum_bytes(bytes: usize, maximum_bytes: Option<usize>) -> Result<(), EdiFormatError> {
    if let Some(maximum) = maximum_bytes
        && bytes > maximum
    {
        return Err(EdiFormatError::X12OutputLimit { bytes, maximum });
    }
    Ok(())
}

fn copy_bytes(text: &str, maximum_bytes: Option<usize>) -> Result<Vec<u8>, EdiFormatError> {
    check_maximum_bytes(text.len(), maximum_bytes)?;
    Ok(text.as_bytes().to_vec())
}

fn best_fit_28591_bmp(unit: u16) -> u8 {
    LATIN1_BEST_FIT
        .binary_search_by_key(&unit, |(code_point, _)| *code_point)
        .map_or(b'?', |index| LATIN1_BEST_FIT[index].1)
}

// Sorted 295-entry BMP best-fit mapping matching `.NET` code-page 28591
// (`System.Text.EncoderLatin1BestFitFallback`). All other BMP scalars above
// U+00FF map to `?`, and non-BMP scalars (UTF-16 surrogate pairs) map to `??`.
#[rustfmt::skip]
const LATIN1_BEST_FIT: &[(u16, u8)] = &[
    (0x0100, 0x41), (0x0101, 0x61), (0x0102, 0x41), (0x0103, 0x61), (0x0104, 0x41), (0x0105, 0x61),
    (0x0106, 0x43), (0x0107, 0x63), (0x0108, 0x43), (0x0109, 0x63), (0x010A, 0x43), (0x010B, 0x63),
    (0x010C, 0x43), (0x010D, 0x63), (0x010E, 0x44), (0x010F, 0x64), (0x0110, 0x44), (0x0111, 0x64),
    (0x0112, 0x45), (0x0113, 0x65), (0x0114, 0x45), (0x0115, 0x65), (0x0116, 0x45), (0x0117, 0x65),
    (0x0118, 0x45), (0x0119, 0x65), (0x011A, 0x45), (0x011B, 0x65), (0x011C, 0x47), (0x011D, 0x67),
    (0x011E, 0x47), (0x011F, 0x67), (0x0120, 0x47), (0x0121, 0x67), (0x0122, 0x47), (0x0123, 0x67),
    (0x0124, 0x48), (0x0125, 0x68), (0x0126, 0x48), (0x0127, 0x68), (0x0128, 0x49), (0x0129, 0x69),
    (0x012A, 0x49), (0x012B, 0x69), (0x012C, 0x49), (0x012D, 0x69), (0x012E, 0x49), (0x012F, 0x69),
    (0x0130, 0x49), (0x0131, 0x69), (0x0134, 0x4A), (0x0135, 0x6A), (0x0136, 0x4B), (0x0137, 0x6B),
    (0x0139, 0x4C), (0x013A, 0x6C), (0x013B, 0x4C), (0x013C, 0x6C), (0x013D, 0x4C), (0x013E, 0x6C),
    (0x0141, 0x4C), (0x0142, 0x6C), (0x0143, 0x4E), (0x0144, 0x6E), (0x0145, 0x4E), (0x0146, 0x6E),
    (0x0147, 0x4E), (0x0148, 0x6E), (0x014C, 0x4F), (0x014D, 0x6F), (0x014E, 0x4F), (0x014F, 0x6F),
    (0x0150, 0x4F), (0x0151, 0x6F), (0x0152, 0x4F), (0x0153, 0x6F), (0x0154, 0x52), (0x0155, 0x72),
    (0x0156, 0x52), (0x0157, 0x72), (0x0158, 0x52), (0x0159, 0x72), (0x015A, 0x53), (0x015B, 0x73),
    (0x015C, 0x53), (0x015D, 0x73), (0x015E, 0x53), (0x015F, 0x73), (0x0160, 0x53), (0x0161, 0x73),
    (0x0162, 0x54), (0x0163, 0x74), (0x0164, 0x54), (0x0165, 0x74), (0x0166, 0x54), (0x0167, 0x74),
    (0x0168, 0x55), (0x0169, 0x75), (0x016A, 0x55), (0x016B, 0x75), (0x016C, 0x55), (0x016D, 0x75),
    (0x016E, 0x55), (0x016F, 0x75), (0x0170, 0x55), (0x0171, 0x75), (0x0172, 0x55), (0x0173, 0x75),
    (0x0174, 0x57), (0x0175, 0x77), (0x0176, 0x59), (0x0177, 0x79), (0x0178, 0x59), (0x0179, 0x5A),
    (0x017A, 0x7A), (0x017B, 0x5A), (0x017C, 0x7A), (0x017D, 0x5A), (0x017E, 0x7A), (0x0180, 0x62),
    (0x0189, 0x44), (0x0191, 0x46), (0x0192, 0x66), (0x0197, 0x49), (0x019A, 0x6C), (0x019F, 0x4F),
    (0x01A0, 0x4F), (0x01A1, 0x6F), (0x01AB, 0x74), (0x01AE, 0x54), (0x01AF, 0x55), (0x01B0, 0x75),
    (0x01B6, 0x7A), (0x01CD, 0x41), (0x01CE, 0x61), (0x01CF, 0x49), (0x01D0, 0x69), (0x01D1, 0x4F),
    (0x01D2, 0x6F), (0x01D3, 0x55), (0x01D4, 0x75), (0x01D5, 0x55), (0x01D6, 0x75), (0x01D7, 0x55),
    (0x01D8, 0x75), (0x01D9, 0x55), (0x01DA, 0x75), (0x01DB, 0x55), (0x01DC, 0x75), (0x01DE, 0x41),
    (0x01DF, 0x61), (0x01E4, 0x47), (0x01E5, 0x67), (0x01E6, 0x47), (0x01E7, 0x67), (0x01E8, 0x4B),
    (0x01E9, 0x6B), (0x01EA, 0x4F), (0x01EB, 0x6F), (0x01EC, 0x4F), (0x01ED, 0x6F), (0x01F0, 0x6A),
    (0x0261, 0x67), (0x02B9, 0x27), (0x02BA, 0x22), (0x02BC, 0x27), (0x02C4, 0x5E), (0x02C6, 0x5E),
    (0x02C8, 0x27), (0x02CB, 0x60), (0x02CD, 0x5F), (0x02DC, 0x7E), (0x0300, 0x60), (0x0302, 0x5E),
    (0x0303, 0x7E), (0x030E, 0x22), (0x0331, 0x5F), (0x0332, 0x5F), (0x2000, 0x20), (0x2001, 0x20),
    (0x2002, 0x20), (0x2003, 0x20), (0x2004, 0x20), (0x2005, 0x20), (0x2006, 0x20), (0x2010, 0x2D),
    (0x2011, 0x2D), (0x2013, 0x2D), (0x2014, 0x2D), (0x2018, 0x27), (0x2019, 0x27), (0x201A, 0x2C),
    (0x201C, 0x22), (0x201D, 0x22), (0x201E, 0x22), (0x2022, 0x2E), (0x2026, 0x2E), (0x2032, 0x27),
    (0x2035, 0x60), (0x2039, 0x3C), (0x203A, 0x3E), (0x2122, 0x54), (0xFF01, 0x21), (0xFF02, 0x22),
    (0xFF03, 0x23), (0xFF04, 0x24), (0xFF05, 0x25), (0xFF06, 0x26), (0xFF07, 0x27), (0xFF08, 0x28),
    (0xFF09, 0x29), (0xFF0A, 0x2A), (0xFF0B, 0x2B), (0xFF0C, 0x2C), (0xFF0D, 0x2D), (0xFF0E, 0x2E),
    (0xFF0F, 0x2F), (0xFF10, 0x30), (0xFF11, 0x31), (0xFF12, 0x32), (0xFF13, 0x33), (0xFF14, 0x34),
    (0xFF15, 0x35), (0xFF16, 0x36), (0xFF17, 0x37), (0xFF18, 0x38), (0xFF19, 0x39), (0xFF1A, 0x3A),
    (0xFF1B, 0x3B), (0xFF1C, 0x3C), (0xFF1D, 0x3D), (0xFF1E, 0x3E), (0xFF20, 0x40), (0xFF21, 0x41),
    (0xFF22, 0x42), (0xFF23, 0x43), (0xFF24, 0x44), (0xFF25, 0x45), (0xFF26, 0x46), (0xFF27, 0x47),
    (0xFF28, 0x48), (0xFF29, 0x49), (0xFF2A, 0x4A), (0xFF2B, 0x4B), (0xFF2C, 0x4C), (0xFF2D, 0x4D),
    (0xFF2E, 0x4E), (0xFF2F, 0x4F), (0xFF30, 0x50), (0xFF31, 0x51), (0xFF32, 0x52), (0xFF33, 0x53),
    (0xFF34, 0x54), (0xFF35, 0x55), (0xFF36, 0x56), (0xFF37, 0x57), (0xFF38, 0x58), (0xFF39, 0x59),
    (0xFF3A, 0x5A), (0xFF3B, 0x5B), (0xFF3C, 0x5C), (0xFF3D, 0x5D), (0xFF3E, 0x5E), (0xFF3F, 0x5F),
    (0xFF40, 0x60), (0xFF41, 0x61), (0xFF42, 0x62), (0xFF43, 0x63), (0xFF44, 0x64), (0xFF45, 0x65),
    (0xFF46, 0x66), (0xFF47, 0x67), (0xFF48, 0x68), (0xFF49, 0x69), (0xFF4A, 0x6A), (0xFF4B, 0x6B),
    (0xFF4C, 0x6C), (0xFF4D, 0x6D), (0xFF4E, 0x6E), (0xFF4F, 0x6F), (0xFF50, 0x70), (0xFF51, 0x71),
    (0xFF52, 0x72), (0xFF53, 0x73), (0xFF54, 0x74), (0xFF55, 0x75), (0xFF56, 0x76), (0xFF57, 0x77),
    (0xFF58, 0x78), (0xFF59, 0x79), (0xFF5A, 0x7A), (0xFF5B, 0x7B), (0xFF5C, 0x7C), (0xFF5D, 0x7D),
    (0xFF5E, 0x7E),
];

#[cfg(test)]
mod tests {
    use ir::{Instance, ScalarType, SchemaNode, Value};

    use super::*;
    use crate::x12::{
        OutputOptions, X12SegmentLineEnding, to_bytes_with_output_options,
        to_document_bytes_with_output_options, to_document_string_with_output_options,
        to_string_with_output_options,
    };

    fn segment(name: &str, values: &[&str]) -> (SchemaNode, (String, Instance)) {
        let names: Vec<String> = (1..=values.len())
            .map(|index| format!("{index:02}"))
            .collect();
        (
            SchemaNode::group(
                name,
                names
                    .iter()
                    .map(|field| SchemaNode::scalar(field, ScalarType::String))
                    .collect(),
            ),
            (
                name.into(),
                Instance::Group(
                    names
                        .into_iter()
                        .zip(
                            values
                                .iter()
                                .map(|value| Instance::Scalar(Value::String((*value).into()))),
                        )
                        .collect::<Vec<_>>()
                        .into(),
                ),
            ),
        )
    }

    fn single_note(text: &str) -> (SchemaNode, Instance) {
        let (schema, field) = segment("NTE", &[text]);
        (
            SchemaNode::group("Document", vec![schema]),
            Instance::Group(vec![field].into()),
        )
    }

    fn interchange_with_note(note: &str) -> (SchemaNode, Instance) {
        let pairs = [
            segment(
                "ISA",
                &[
                    "00",
                    "",
                    "00",
                    "",
                    "ZZ",
                    "SENDER-01",
                    "ZZ",
                    "RECEIVER-01",
                    "261009",
                    "1030",
                    "U",
                    "00401",
                    "000000321",
                    "0",
                    "P",
                    ":",
                ],
            ),
            segment(
                "GS",
                &[
                    "OW",
                    "SENDER-01",
                    "RECEIVER-01",
                    "20261009",
                    "1030",
                    "00321",
                    "X",
                    "004010",
                ],
            ),
            segment("ST", &["940", "0009"]),
            segment("NTE", &[note]),
            segment("SE", &["3", "0009"]),
            segment("GE", &["1", "00321"]),
            segment("IEA", &["1", "000000321"]),
        ];
        let (schemas, fields): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
        (
            SchemaNode::group("Interchange", schemas),
            Instance::Group(fields.into()),
        )
    }

    #[test]
    fn default_utf8_matches_string_entrypoints() {
        let options = OutputOptions::default();
        assert_eq!(options.output_encoding, X12OutputEncoding::Utf8);
        let (schema, instance) = single_note("Caf\u{00E9} \u{2014} \u{20AC} \u{1F69A}");
        let expected_str = to_string_with_output_options(&schema, &instance, options).unwrap();
        let expected_doc =
            to_document_string_with_output_options(&schema, &instance, options).unwrap();
        assert_eq!(
            to_bytes_with_output_options(&schema, &instance, options).unwrap(),
            expected_str.into_bytes()
        );
        assert_eq!(
            to_document_bytes_with_output_options(&schema, &instance, options).unwrap(),
            expected_doc.into_bytes()
        );
    }

    #[test]
    fn iso8859_1_strict_encodes_latin1_and_rejects_higher_scalars() {
        let all_latin1: String = (0u8..=u8::MAX).map(char::from).collect();
        let expected_latin1: Vec<u8> = (0u8..=u8::MAX).collect();
        assert_eq!(
            encode_x12_bytes(&all_latin1, X12OutputEncoding::Iso8859_1Strict, None).unwrap(),
            expected_latin1
        );
        assert_eq!(
            encode_x12_bytes("Caf\u{00E9}", X12OutputEncoding::Iso8859_1Strict, None).unwrap(),
            b"Caf\xE9"
        );
        for offending in ['\u{0100}', '\u{20AC}', '\u{1F69A}'] {
            let input = format!("Caf\u{00E9}{offending}");
            let error =
                encode_x12_bytes(&input, X12OutputEncoding::Iso8859_1Strict, None).unwrap_err();
            assert!(
                matches!(
                    error,
                    EdiFormatError::UnencodableCharacter {
                        encoding: "ISO-8859-1",
                        character,
                    } if character == offending
                ),
                "unexpected error for {offending:?}: {error:?}"
            );
            assert!(error.to_string().contains("ISO-8859-1"));
        }
    }

    #[test]
    fn iso8859_1_replacement_maps_above_latin1_to_question_mark() {
        assert_eq!(
            encode_x12_bytes(
                "Caf\u{00E9} \u{2014} \u{20AC} \u{1F69A}",
                X12OutputEncoding::Iso8859_1Replacement,
                None,
            )
            .unwrap(),
            b"Caf\xE9 ? ? ?"
        );
        let all_latin1: String = (0u8..=u8::MAX).map(char::from).collect();
        let expected_latin1: Vec<u8> = (0u8..=u8::MAX).collect();
        assert_eq!(
            encode_x12_bytes(&all_latin1, X12OutputEncoding::Iso8859_1Replacement, None).unwrap(),
            expected_latin1
        );
    }

    #[test]
    fn best_fit_28591_table_invariants_and_mappings() {
        assert_eq!(LATIN1_BEST_FIT.len(), 295);
        for pair in LATIN1_BEST_FIT.windows(2) {
            assert!(
                pair[0].0 < pair[1].0,
                "table must be strictly sorted: {:#06X} >= {:#06X}",
                pair[0].0,
                pair[1].0
            );
        }
        for &(code_point, _) in LATIN1_BEST_FIT {
            assert!(
                code_point >= 0x0100,
                "unexpected Latin-1 entry {code_point:#06X}"
            );
            assert!(
                !(0xD800..=0xDFFF).contains(&code_point),
                "surrogate entry {code_point:#06X}"
            );
        }

        let best_fit = X12OutputEncoding::Iso8859_1BestFit28591;
        for (input, expected) in [
            ("\u{00E9}", &b"\xE9"[..]),
            ("\u{2122}", &b"T"[..]),
            ("\u{2014}", &b"-"[..]),
            ("\u{20AC}", &b"?"[..]),
            ("\u{201C}", &b"\""[..]),
            ("\u{201D}", &b"\""[..]),
            ("\u{2018}", &b"'"[..]),
            ("\u{2019}", &b"'"[..]),
            ("\u{2026}", &b"."[..]),
            ("\u{1F69A}", &b"??"[..]),
        ] {
            assert_eq!(
                encode_x12_bytes(input, best_fit, None).unwrap(),
                expected,
                "mismatch for {input:?}"
            );
        }
        let sample = "Caf\u{00E9} \u{2014} \u{2122} \u{201C}hi\u{201D} \
            \u{2018}ok\u{2019}\u{2026} \u{20AC} \u{1F69A}";
        assert_eq!(
            encode_x12_bytes(sample, best_fit, None).unwrap(),
            b"Caf\xE9 - T \"hi\" 'ok'. ? ??"
        );
    }

    #[test]
    fn maximum_bytes_enforced_on_encoded_length() {
        assert!(matches!(
            encode_x12_bytes("Caf\u{00E9}", X12OutputEncoding::Utf8, Some(4)),
            Err(EdiFormatError::X12OutputLimit {
                bytes: 5,
                maximum: 4,
            })
        ));
        assert_eq!(
            encode_x12_bytes("Caf\u{00E9}", X12OutputEncoding::Utf8, Some(5)).unwrap(),
            "Caf\u{00E9}".as_bytes()
        );
        for encoding in [
            X12OutputEncoding::Iso8859_1Strict,
            X12OutputEncoding::Iso8859_1Replacement,
            X12OutputEncoding::Iso8859_1BestFit28591,
        ] {
            assert_eq!(
                encode_x12_bytes("Caf\u{00E9}", encoding, Some(4)).unwrap(),
                b"Caf\xE9"
            );
            assert!(matches!(
                encode_x12_bytes("Caf\u{00E9}", encoding, Some(3)),
                Err(EdiFormatError::X12OutputLimit {
                    bytes: 4,
                    maximum: 3,
                })
            ));
        }
        let best_fit = X12OutputEncoding::Iso8859_1BestFit28591;
        let replacement = X12OutputEncoding::Iso8859_1Replacement;
        assert_eq!(
            encode_x12_bytes("\u{1F69A}", best_fit, Some(2)).unwrap(),
            b"??"
        );
        assert!(matches!(
            encode_x12_bytes("\u{1F69A}", best_fit, Some(1)),
            Err(EdiFormatError::X12OutputLimit {
                bytes: 2,
                maximum: 1,
            })
        ));
        assert_eq!(
            encode_x12_bytes("\u{1F69A}", replacement, Some(1)).unwrap(),
            b"?"
        );

        // "NTE*Café~\n" is 11 UTF-8 bytes and 10 ISO-8859-1 bytes.
        let (schema, instance) = single_note("Caf\u{00E9}");
        assert!(matches!(
            to_bytes_with_output_options(
                &schema,
                &instance,
                OutputOptions::default().with_maximum_bytes(10),
            ),
            Err(EdiFormatError::X12OutputLimit {
                bytes: 11,
                maximum: 10,
            })
        ));
        for encoding in [
            X12OutputEncoding::Iso8859_1Strict,
            X12OutputEncoding::Iso8859_1Replacement,
            X12OutputEncoding::Iso8859_1BestFit28591,
        ] {
            let options = OutputOptions::default().with_output_encoding(encoding);
            assert_eq!(
                to_bytes_with_output_options(&schema, &instance, options.with_maximum_bytes(10))
                    .unwrap(),
                b"NTE*Caf\xE9~\n"
            );
            assert!(matches!(
                to_bytes_with_output_options(&schema, &instance, options.with_maximum_bytes(9)),
                Err(EdiFormatError::X12OutputLimit {
                    bytes: 10,
                    maximum: 9,
                })
            ));
            assert!(matches!(
                to_bytes_with_output_options(&schema, &instance, options.with_maximum_bytes(1)),
                Err(EdiFormatError::X12OutputLimit { bytes, maximum: 1 }) if bytes > 1
            ));
        }

        let empty_schema = SchemaNode::group("Document", vec![]);
        let empty_instance = Instance::Group(vec![].into());
        assert_eq!(
            to_bytes_with_output_options(
                &empty_schema,
                &empty_instance,
                OutputOptions::default()
                    .with_output_encoding(X12OutputEncoding::Iso8859_1Strict)
                    .with_maximum_bytes(0),
            )
            .unwrap(),
            b""
        );
    }

    #[test]
    fn end_to_end_interchange_bytes_with_isa_and_latin1_body() {
        let (schema, instance) = interchange_with_note("Caf\u{00E9}");
        let mut expected = Vec::new();
        expected.extend_from_slice(
            b"ISA*00*          *00*          *ZZ*SENDER-01      *ZZ*RECEIVER-01    *261009*1030*U*00401*000000321*0*P*:~\n",
        );
        expected.extend_from_slice(b"GS*OW*SENDER-01*RECEIVER-01*20261009*1030*00321*X*004010~\n");
        expected.extend_from_slice(b"ST*940*0009~\n");
        expected.extend_from_slice(b"NTE*Caf\xE9~\n");
        expected.extend_from_slice(b"SE*3*0009~\n");
        expected.extend_from_slice(b"GE*1*00321~\n");
        expected.extend_from_slice(b"IEA*1*000000321~\n");

        let strict =
            OutputOptions::default().with_output_encoding(X12OutputEncoding::Iso8859_1Strict);
        assert_eq!(
            to_bytes_with_output_options(&schema, &instance, strict).unwrap(),
            expected
        );
        assert_eq!(
            to_document_bytes_with_output_options(&schema, &instance, strict).unwrap(),
            expected
        );

        let (euro_schema, euro_instance) = interchange_with_note("Caf\u{00E9} \u{20AC}");
        assert!(matches!(
            to_bytes_with_output_options(&euro_schema, &euro_instance, strict),
            Err(EdiFormatError::UnencodableCharacter {
                encoding: "ISO-8859-1",
                character: '\u{20AC}',
            })
        ));

        let (rich_schema, rich_instance) =
            interchange_with_note("Caf\u{00E9} \u{2014} \u{2122} \u{20AC} \u{1F69A}");
        let replacement =
            OutputOptions::default().with_output_encoding(X12OutputEncoding::Iso8859_1Replacement);
        let replacement_bytes =
            to_bytes_with_output_options(&rich_schema, &rich_instance, replacement).unwrap();
        assert!(
            replacement_bytes
                .windows(b"NTE*Caf\xE9 ? ? ? ?~\n".len())
                .any(|window| window == b"NTE*Caf\xE9 ? ? ? ?~\n")
        );

        let best_fit_crlf = OutputOptions::default()
            .with_segment_line_ending(X12SegmentLineEnding::CrLf)
            .with_output_encoding(X12OutputEncoding::Iso8859_1BestFit28591);
        let expected_crlf = expected
            .iter()
            .flat_map(|&byte| {
                if byte == b'\n' {
                    vec![b'\r', b'\n']
                } else {
                    vec![byte]
                }
            })
            .collect::<Vec<_>>();
        let expected_best_fit = replace_subslice(
            &expected_crlf,
            b"NTE*Caf\xE9~\r\n",
            b"NTE*Caf\xE9 - T ? ??~\r\n",
        );
        assert_eq!(
            to_bytes_with_output_options(&rich_schema, &rich_instance, best_fit_crlf).unwrap(),
            expected_best_fit
        );
        assert_eq!(
            to_document_bytes_with_output_options(&rich_schema, &rich_instance, best_fit_crlf)
                .unwrap(),
            expected_best_fit
        );
    }

    fn replace_subslice(haystack: &[u8], needle: &[u8], replacement: &[u8]) -> Vec<u8> {
        let start = haystack
            .windows(needle.len())
            .position(|window| window == needle)
            .expect("expected segment present");
        let mut out = Vec::with_capacity(haystack.len() - needle.len() + replacement.len());
        out.extend_from_slice(&haystack[..start]);
        out.extend_from_slice(replacement);
        out.extend_from_slice(&haystack[start + needle.len()..]);
        out
    }
}
