use std::ffi::OsString;
use std::io::Write;

use clap::Parser;
use clap::error::ErrorKind;
use test_support::TempDir;

use crate::{Cli, Command, execute};

mod pdf_evidence_flag_tests {
    use super::*;

    fn retain(path: &std::path::Path, bytes: &[u8]) {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap();
        file.write_all(bytes).unwrap();
        file.sync_all().unwrap();
    }

    #[test]
    fn retention_requires_the_worker_before_execution() {
        let args = [
            "ferrule",
            "run",
            "--project",
            "absent.json",
            "--input",
            "input.xml",
            "--output",
            "output.xml",
            "--keep-pdf-evidence",
        ];
        let result = Cli::try_parse_from(args);
        eprintln!(
            "arguments={args:?}; full original clap error={:?}",
            result.as_ref().err()
        );
        let error = result
            .err()
            .expect("retention without a worker was admitted");
        assert_eq!(error.kind(), ErrorKind::MissingRequiredArgument);
        assert!(error.to_string().contains("--pdf-worker"));
    }

    #[test]
    fn retention_and_worker_flags_parse_together_without_execution() {
        let args = [
            "ferrule",
            "run",
            "--project",
            "absent.json",
            "--input",
            "input.xml",
            "--output",
            "output.xml",
            "--pdf-worker",
            "--keep-pdf-evidence",
        ];
        let parsed = Cli::try_parse_from(args);
        eprintln!(
            "arguments={args:?}; full original clap error={:?}",
            parsed.as_ref().err()
        );
        let parsed = parsed.unwrap();
        let actual = match parsed.command {
            Command::Run {
                pdf_worker,
                keep_pdf_evidence,
                ..
            } => (pdf_worker, keep_pdf_evidence),
            _ => panic!("run command was not parsed"),
        };
        eprintln!("full original parsed worker/retention tuple={actual:?}");
        assert_eq!(actual, (true, true));
    }

    #[test]
    fn retained_worker_standard_stream_refusals_precede_loading_and_publication() {
        let _cleanup = TempDir::new("pdf-evidence-flags").unwrap();
        let root = _cleanup.path().to_path_buf();
        for (key, input_stream) in [("stdin", true), ("stdout", false)] {
            let output = root.join(format!("{key}.xml"));
            std::fs::write(&output, b"sentinel").unwrap();
            let trace = root.join(format!("{key}.trace.json"));
            let args = vec![
                OsString::from("ferrule"),
                OsString::from("run"),
                OsString::from("--project"),
                root.join("absent-project.json").into_os_string(),
                OsString::from("--input"),
                if input_stream {
                    OsString::from("-")
                } else {
                    root.join("absent-input.pdf").into_os_string()
                },
                OsString::from("--output"),
                if input_stream {
                    output.clone().into_os_string()
                } else {
                    OsString::from("-")
                },
                OsString::from("--pdf-worker"),
                OsString::from("--keep-pdf-evidence"),
                OsString::from("--trace-json"),
                trace.clone().into_os_string(),
            ];
            retain(
                &root.join(format!("{key}.arguments.original.txt")),
                format!("{args:#?}").as_bytes(),
            );
            let parsed = Cli::try_parse_from(args);
            retain(
                &root.join(format!("{key}.parse-error.original.txt")),
                format!("{:?}", parsed.as_ref().err()).as_bytes(),
            );
            let result = execute(parsed.unwrap());
            retain(
                &root.join(format!("{key}.outcome.original.txt")),
                format!("{result:#?}").as_bytes(),
            );
            let output_bytes = std::fs::read(&output).unwrap();
            let trace_exists = trace.exists();
            retain(&root.join(format!("{key}.output.original")), &output_bytes);
            retain(
                &root.join(format!("{key}.trace-state.original.txt")),
                format!("{trace_exists}").as_bytes(),
            );
            assert_eq!(
                result.unwrap_err().to_string(),
                "--pdf-worker requires filesystem input and output; standard-stream payloads remain in-process"
            );
            assert_eq!(output_bytes, b"sentinel");
            assert!(!trace_exists);
        }
        // Each retained file is synced above; directory syncing is Unix-specific.
        #[cfg(unix)]
        std::fs::File::open(&root).unwrap().sync_all().unwrap();
    }
}
