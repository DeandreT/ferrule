use std::ffi::OsString;

use clap::Parser;
use clap::error::ErrorKind;
use test_support::TempDir;

use crate::{Cli, Command, execute};

mod x12_envelope_flag_tests {
    use super::*;

    #[test]
    fn explicit_envelope_flags_require_the_x12_companion_and_known_values() {
        for flag in [
            "--x12-source-envelope-profile",
            "--x12-target-envelope-profile",
        ] {
            let base = [
                "ferrule",
                "generate",
                "--project",
                "unused.json",
                "--language",
                "csharp",
                "--out",
                "unused-output",
            ];
            let mut absent = base.to_vec();
            absent.extend([flag, "grouped-transactions"]);
            let result = Cli::try_parse_from(&absent);
            eprintln!(
                "arguments={absent:?}; original outcome={:?}",
                result.as_ref().err()
            );
            assert_eq!(
                result.err().unwrap().kind(),
                ErrorKind::MissingRequiredArgument
            );
            for value in [
                "single-transaction",
                "grouped-transactions",
                "repeating-interchanges",
            ] {
                let mut accepted = base.to_vec();
                accepted.extend(["--x12-adapters", flag, value]);
                let result = Cli::try_parse_from(&accepted);
                eprintln!(
                    "arguments={accepted:?}; original outcome={:?}",
                    result.as_ref().err()
                );
                assert!(result.is_ok());
            }
            let mut invalid = base.to_vec();
            invalid.extend(["--x12-adapters", flag, "automatic"]);
            let result = Cli::try_parse_from(&invalid);
            eprintln!(
                "arguments={invalid:?}; original outcome={:?}",
                result.as_ref().err()
            );
            assert_eq!(result.err().unwrap().kind(), ErrorKind::InvalidValue);
        }
    }

    #[test]
    fn legacy_envelope_value_selects_repeating_interchanges_on_each_side() {
        for (flag, source) in [
            ("--x12-source-envelope-profile", true),
            ("--x12-target-envelope-profile", false),
        ] {
            let arguments = [
                "ferrule",
                "generate",
                "--project",
                "unused.json",
                "--language",
                "csharp",
                "--out",
                "unused-output",
                "--x12-adapters",
                flag,
                "mapforce-interchanges",
            ];
            let parsed = Cli::try_parse_from(arguments);
            let Command::Generate {
                x12_source_envelope_profile,
                x12_target_envelope_profile,
                ..
            } = parsed.unwrap().command
            else {
                panic!("generate subcommand");
            };
            let (selected, other) = if source {
                (x12_source_envelope_profile, x12_target_envelope_profile)
            } else {
                (x12_target_envelope_profile, x12_source_envelope_profile)
            };
            assert_eq!(
                selected.map(codegen::X12EnvelopeProfile::from),
                Some(codegen::X12EnvelopeProfile::REPEATING_INTERCHANGES)
            );
            assert!(other.is_none());
            let mut misspelled = arguments;
            misspelled[10] = "map-force-interchanges";
            let result = Cli::try_parse_from(misspelled);
            assert_eq!(result.err().unwrap().kind(), ErrorKind::InvalidValue);
        }
    }

    #[test]
    fn rust_grouped_flag_requires_an_explicit_runtime_path() {
        let _cleanup = TempDir::new("grouped-x12-flag").unwrap();
        let root = _cleanup.path().to_path_buf();
        let output = root.join("absent-parent/output");
        let args = vec![
            OsString::from("ferrule"),
            OsString::from("generate"),
            OsString::from("--project"),
            root.join("absent-project.json").into_os_string(),
            OsString::from("--language"),
            OsString::from("rust"),
            OsString::from("--out"),
            output.clone().into_os_string(),
            OsString::from("--x12-adapters"),
            OsString::from("--x12-source-envelope-profile"),
            OsString::from("grouped-transactions"),
        ];
        std::fs::write(root.join("ARGUMENTS.original.txt"), format!("{args:#?}")).unwrap();
        let result = execute(Cli::try_parse_from(args).unwrap());
        std::fs::write(root.join("OUTCOME.original.txt"), format!("{result:#?}")).unwrap();
        assert_eq!(
            result.unwrap_err().to_string(),
            "--rust-runtime-path is required for --language rust until the runtime crate is published"
        );
        assert!(!output.parent().unwrap().exists());
    }
}

mod static_document_flag_tests {
    use super::*;

    #[test]
    fn static_document_flag_conflicts_with_other_optional_profiles() {
        for option in ["--csv-output", "--json5-adapters", "--x12-adapters"] {
            let args = [
                "ferrule",
                "generate",
                "--project",
                "unused.json",
                "--language",
                "csharp",
                "--out",
                "unused-output",
                "--static-document-adapters",
                option,
            ];
            let result = Cli::try_parse_from(args);
            let error = result
                .err()
                .expect("mutually exclusive optional profiles were admitted");
            eprintln!("arguments={args:?}; original clap error={error}");
            assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
        }
    }

    #[test]
    fn envelope_profiles_require_an_x12_or_static_document_adapter() {
        let base = [
            "ferrule",
            "generate",
            "--project",
            "unused.json",
            "--language",
            "csharp",
            "--out",
            "unused-output",
            "--x12-target-envelope-profile",
            "repeating-interchanges",
        ];
        let result = Cli::try_parse_from(base);
        assert_eq!(
            result.err().unwrap().kind(),
            ErrorKind::MissingRequiredArgument
        );
        let mut static_documents = base.to_vec();
        static_documents.push("--static-document-adapters");
        let Command::Generate {
            x12_target_envelope_profile,
            static_document_adapters,
            ..
        } = Cli::try_parse_from(static_documents).unwrap().command
        else {
            panic!("generate subcommand");
        };
        assert!(static_document_adapters);
        assert_eq!(
            x12_target_envelope_profile.map(codegen::X12EnvelopeProfile::from),
            Some(codegen::X12EnvelopeProfile::REPEATING_INTERCHANGES)
        );
    }

    #[test]
    fn static_document_flag_backend_refusal_precedes_project_and_runtime_loading() {
        let _cleanup = TempDir::new("static-document-flag").unwrap();
        let root = _cleanup.path().to_path_buf();
        let input = root.join("absent-project.json");
        let output = root.join("absent-parent/output");
        let args = vec![
            OsString::from("ferrule"),
            OsString::from("generate"),
            OsString::from("--project"),
            input.into_os_string(),
            OsString::from("--language"),
            OsString::from("rust"),
            OsString::from("--out"),
            output.clone().into_os_string(),
            OsString::from("--static-document-adapters"),
        ];
        std::fs::write(root.join("ARGUMENTS.original.txt"), format!("{args:#?}")).unwrap();
        let result = execute(Cli::try_parse_from(args).unwrap());
        std::fs::write(root.join("OUTCOME.original.txt"), format!("{result:#?}")).unwrap();
        assert_eq!(
            result.unwrap_err().to_string(),
            "--static-document-adapters currently requires --language csharp"
        );
        assert!(!output.parent().unwrap().exists());
    }
}

mod csv_x12_flag_tests {
    use super::*;

    #[test]
    fn csv_x12_target_profile_is_explicit_required_and_value_checked() {
        let base = [
            "ferrule",
            "generate",
            "--project",
            "absent.json",
            "--language",
            "csharp",
            "--out",
            "absent-output",
        ];
        for (value, wanted) in [
            (
                "single-transaction",
                codegen::X12EnvelopeProfile::SingleTransaction,
            ),
            (
                "grouped-transactions",
                codegen::X12EnvelopeProfile::GroupedTransactions,
            ),
        ] {
            let mut missing = base.to_vec();
            missing.extend(["--csv-x12-target-envelope-profile", value]);
            assert_eq!(
                Cli::try_parse_from(&missing)
                    .err()
                    .expect("required CSV companion")
                    .kind(),
                ErrorKind::MissingRequiredArgument
            );
            let mut selected = base.to_vec();
            selected.extend([
                "--csv-x12-adapters",
                "--csv-x12-target-envelope-profile",
                value,
            ]);
            let parsed = Cli::try_parse_from(selected).unwrap();
            let Command::Generate {
                csv_x12_target_envelope_profile,
                ..
            } = parsed.command
            else {
                panic!("generate");
            };
            assert_eq!(
                csv_x12_target_envelope_profile.map(codegen::X12EnvelopeProfile::from),
                Some(wanted)
            );
        }
        let mut absent = base.to_vec();
        absent.push("--csv-x12-adapters");
        let parsed = Cli::try_parse_from(absent).unwrap();
        let Command::Generate {
            csv_x12_target_envelope_profile,
            ..
        } = parsed.command
        else {
            panic!("generate");
        };
        assert!(csv_x12_target_envelope_profile.is_none());
        let mut invalid = base.to_vec();
        invalid.extend([
            "--csv-x12-adapters",
            "--csv-x12-target-envelope-profile",
            "automatic",
        ]);
        assert_eq!(
            Cli::try_parse_from(invalid)
                .err()
                .expect("invalid profile")
                .kind(),
            ErrorKind::InvalidValue
        );
    }

    #[test]
    fn csv_x12_grouped_target_flag_keeps_early_backend_refusal() {
        let _cleanup = TempDir::new("csv-x12-explicit").unwrap();
        let root = _cleanup.path().to_path_buf();
        let output = root.join("absent-parent/output");
        let args = vec![
            OsString::from("ferrule"),
            OsString::from("generate"),
            OsString::from("--project"),
            root.join("absent-project.json").into_os_string(),
            OsString::from("--language"),
            OsString::from("rust"),
            OsString::from("--out"),
            output.clone().into_os_string(),
            OsString::from("--csv-x12-adapters"),
            OsString::from("--csv-x12-target-envelope-profile"),
            OsString::from("grouped-transactions"),
        ];
        let result = execute(Cli::try_parse_from(args).unwrap());
        assert_eq!(
            result.unwrap_err().to_string(),
            "--csv-x12-adapters requires --language csharp"
        );
        assert!(!output.parent().unwrap().exists());
    }

    #[test]
    fn csv_x12_flag_conflicts_before_project_loading() {
        for option in [
            "--csv-output",
            "--json5-adapters",
            "--x12-adapters",
            "--static-document-adapters",
        ] {
            let args = [
                "ferrule",
                "generate",
                "--project",
                "absent.json",
                "--language",
                "csharp",
                "--out",
                "absent-output",
                "--csv-x12-adapters",
                option,
            ];
            let result = Cli::try_parse_from(args);
            let error = result
                .err()
                .expect("mutually exclusive adapters were admitted");
            eprintln!("arguments={args:?}; full original clap error={error}");
            assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
        }
    }

    #[test]
    fn csv_x12_flag_backend_refusal_precedes_project_and_runtime_loading() {
        let _cleanup = TempDir::new("csv-x12-flag").unwrap();
        let root = _cleanup.path().to_path_buf();
        let output = root.join("absent-parent/output");
        let args = vec![
            OsString::from("ferrule"),
            OsString::from("generate"),
            OsString::from("--project"),
            root.join("absent-project.json").into_os_string(),
            OsString::from("--language"),
            OsString::from("rust"),
            OsString::from("--out"),
            output.clone().into_os_string(),
            OsString::from("--csv-x12-adapters"),
        ];
        std::fs::write(root.join("ARGUMENTS.original.txt"), format!("{args:#?}")).unwrap();
        let result = execute(Cli::try_parse_from(args).unwrap());
        std::fs::write(root.join("OUTCOME.original.txt"), format!("{result:#?}")).unwrap();
        assert_eq!(
            result.unwrap_err().to_string(),
            "--csv-x12-adapters requires --language csharp"
        );
        assert!(!output.parent().unwrap().exists());
    }
}

mod csv_json_flag_tests {
    use super::*;

    #[test]
    fn csv_json_flag_conflicts_before_project_loading() {
        for option in [
            "--csv-output",
            "--json5-adapters",
            "--x12-adapters",
            "--static-document-adapters",
            "--csv-x12-adapters",
        ] {
            let args = [
                "ferrule",
                "generate",
                "--project",
                "absent.json",
                "--language",
                "csharp",
                "--out",
                "absent-output",
                "--csv-json-adapters",
                option,
            ];
            let result = Cli::try_parse_from(args);
            let error = result
                .err()
                .expect("mutually exclusive profiles were admitted");
            eprintln!("arguments={args:?}; full original clap error={error}");
            assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
        }
    }

    #[test]
    fn csv_json_flag_backend_refusal_precedes_loading() {
        let _cleanup = TempDir::new("csv-json-flag").unwrap();
        let root = _cleanup.path().to_path_buf();
        let output = root.join("absent-parent/output");
        let args = vec![
            OsString::from("ferrule"),
            OsString::from("generate"),
            OsString::from("--project"),
            root.join("absent-project.json").into_os_string(),
            OsString::from("--language"),
            OsString::from("rust"),
            OsString::from("--out"),
            output.clone().into_os_string(),
            OsString::from("--csv-json-adapters"),
        ];
        std::fs::write(root.join("ARGUMENTS.original.txt"), format!("{args:#?}")).unwrap();
        let result = execute(Cli::try_parse_from(args).unwrap());
        std::fs::write(root.join("OUTCOME.original.txt"), format!("{result:#?}")).unwrap();
        assert_eq!(
            result.unwrap_err().to_string(),
            "--csv-json-adapters requires --language csharp"
        );
        assert!(!output.parent().unwrap().exists());
    }
}

mod primary_mapped_csv_flag_tests {
    use super::*;

    fn arguments(language: &str, rows: &str) -> Vec<OsString> {
        [
            "ferrule",
            "generate",
            "--project",
            "absent-document.json",
            "--language",
            language,
            "--out",
            "absent-output",
            "--primary-mapped-csv-documents",
            rows,
        ]
        .into_iter()
        .map(OsString::from)
        .collect()
    }

    #[test]
    fn primary_mapped_csv_flag_preserves_exact_selector_text() {
        for language in ["rust", "csharp"] {
            for rows in ["Entries", " Line Items Ω ", " ", ""] {
                let parsed = Cli::try_parse_from(arguments(language, rows)).unwrap();
                let Command::Generate {
                    primary_mapped_csv_documents,
                    ..
                } = parsed.command
                else {
                    panic!("generate subcommand");
                };
                // Empty text is refused by the existing policy, not rewritten
                // into a default field or a new parser-specific API contract.
                assert_eq!(primary_mapped_csv_documents.as_deref(), Some(rows));
            }
        }
    }

    #[test]
    fn primary_mapped_csv_flag_raw_output_is_explicit() {
        for language in ["rust", "csharp"] {
            let mut args = arguments(language, "Entries");
            args.push("--raw-delimited-crlf".into());
            assert!(matches!(
                Cli::try_parse_from(args).unwrap().command,
                Command::Generate {
                    raw_delimited_crlf: true,
                    primary_mapped_csv_documents: Some(rows),
                    ..
                } if rows == "Entries"
            ));
        }
    }

    #[test]
    fn primary_mapped_csv_flag_conflicts_with_every_other_profile() {
        for option in [
            "--csv-output",
            "--csv-document-output",
            "--json5-adapters",
            "--x12-adapters",
            "--static-document-adapters",
            "--csv-x12-adapters",
            "--csv-json-adapters",
            "--csv-document-adapters",
            "--primary-documents",
            "--primary-csv-documents",
        ] {
            for first in [false, true] {
                let mut args = arguments("csharp", "Entries");
                if first {
                    args.insert(8, option.into());
                } else {
                    args.push(option.into());
                }
                for raw in [false, true] {
                    let mut combined = args.clone();
                    if raw {
                        combined.push("--raw-delimited-crlf".into());
                    }
                    let error = Cli::try_parse_from(combined)
                        .err()
                        .expect("conflicting selectors");
                    assert_eq!(
                        error.kind(),
                        ErrorKind::ArgumentConflict,
                        "{option}: {error}"
                    );
                }
            }
        }
    }

    #[test]
    fn primary_mapped_csv_flag_is_not_an_x12_envelope_host() {
        for option in [
            "--x12-source-envelope-profile",
            "--x12-target-envelope-profile",
            "--csv-x12-target-envelope-profile",
        ] {
            for first in [false, true] {
                let mut args = arguments("csharp", "Entries");
                if first {
                    args.splice(8..8, [option.into(), "grouped-transactions".into()]);
                } else {
                    args.extend([option.into(), "grouped-transactions".into()]);
                }
                let error = Cli::try_parse_from(args)
                    .err()
                    .expect("conflicting envelope profile");
                assert_eq!(
                    error.kind(),
                    ErrorKind::ArgumentConflict,
                    "{option}: {error}"
                );
            }
        }
    }

    #[test]
    fn primary_mapped_csv_flag_keeps_backend_checks_before_loading() {
        let _cleanup = TempDir::new("primary-mapped-csv-flags").unwrap();
        let root = _cleanup.path().to_path_buf();
        let output = root.join("absent-parent/library");
        for (language, extra, message) in [
            (
                "rust",
                vec![],
                "--rust-runtime-path is required for --language rust until the runtime crate is published",
            ),
            (
                "csharp",
                vec!["--rust-runtime-path", "absent-runtime"],
                "--rust-runtime-path applies only to --language rust",
            ),
            (
                "csharp",
                vec!["--rust-package-name", "authored-cli"],
                "--rust-package-name applies only to --language rust",
            ),
            (
                "rust",
                vec![
                    "--rust-runtime-path",
                    "absent-runtime",
                    "--csharp-assembly-name",
                    "Authored.Cli",
                ],
                "--csharp-assembly-name applies only to --language csharp",
            ),
            (
                "rust",
                vec![
                    "--rust-runtime-path",
                    "absent-runtime",
                    "--csharp-namespace",
                    "Authored.Cli",
                ],
                "--csharp-namespace applies only to --language csharp",
            ),
            (
                "rust",
                vec![
                    "--rust-runtime-path",
                    "absent-runtime",
                    "--csharp-class",
                    "PacketMapping",
                ],
                "--csharp-class applies only to --language csharp",
            ),
        ] {
            let mut args = arguments(language, "Entries");
            args[3] = root.join("absent-document.json").into_os_string();
            args[7] = output.clone().into_os_string();
            args.extend(extra.into_iter().map(OsString::from));
            let error = execute(Cli::try_parse_from(args).unwrap()).unwrap_err();
            assert_eq!(error.to_string(), message);
            assert!(!output.parent().unwrap().exists());
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        }
    }
}
