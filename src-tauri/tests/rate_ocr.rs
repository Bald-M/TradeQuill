//! Use the shipping worker to distinguish invalid PDFs from valid image-only pages.
#[path = "support/pdf.rs"]
mod pdf;
#[path = "../src/catalog/pdf_process.rs"]
mod pdf_process;

fn scan(bytes: Vec<u8>) -> Result<Vec<pdf_process::KnowledgePage>, String> {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_tradequill"));
    command.args(["--tradequill-extract-pdf", "--rate-original"]);
    pdf_process::parse(command, bytes, pdf_process::PDF_TIMEOUT)
}

#[test]
fn damaged_documents_are_rejected_but_unreadable_scans_can_be_entered_manually() {
    assert!(scan(b"%PDF-1.7".to_vec()).is_err());
    assert!(scan(pdf::synthetic_pdf(&[None])).unwrap()[0]
        .text
        .is_empty());
    assert!(scan(pdf::synthetic_pdf(&[None; 101])).is_err());
    let manual = scan(pdf::synthetic_pdf(&[None; 6])).unwrap();
    assert_eq!(manual.len(), 6);
    assert!(manual.iter().all(|p| p.text.is_empty()));
}

#[test]
fn usable_text_is_preserved_only_when_every_page_has_text() {
    let text = Some("USD 18.35/kg");
    let pages = scan(pdf::synthetic_pdf(&[text, text])).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(pages.iter().all(|p| p.text.contains("18.35")));
    let mixed = scan(pdf::synthetic_pdf(&[text, None])).unwrap();
    assert_eq!(mixed.len(), 2);
    assert!(mixed.iter().all(|p| p.text.is_empty()));
}
