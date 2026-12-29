//! 系统 OCR 只在独立子进程运行。原件从 stdin 传入，不经过文件路径、网络或模型。
use crate::catalog::pdf_process;
use std::{io::Read, process::Command, time::Duration};
const FLAG: &str = "--tradequill-rate-ocr";
const MAX_PAGES: usize = 5;

pub(super) fn recognize(bytes: &[u8]) -> Option<String> {
    let mut command = Command::new(std::env::current_exe().ok()?);
    command.arg(FLAG);
    let pages = pdf_process::parse(command, bytes.to_owned(), Duration::from_secs(30)).ok()?;
    if pages.iter().any(|p| p.text.trim().is_empty()) {
        return None;
    }
    let text = pages
        .into_iter()
        .map(|page| page.text)
        .collect::<Vec<_>>()
        .join("\n");
    Some(text)
}

pub(crate) fn maybe_run_worker() -> bool {
    if !std::env::args().any(|a| a == FLAG) {
        return false;
    }
    let mut bytes = Vec::new();
    let read = std::io::stdin()
        .take((super::MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes);
    let pages = if read.is_ok() && bytes.len() <= super::MAX_BYTES {
        platform::extract(&bytes)
    } else {
        None
    };
    let pages = pages
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, text)| pdf_process::KnowledgePage {
            page: (i + 1) as i64,
            text,
        })
        .collect::<Vec<_>>();
    let _ = serde_json::to_writer(
        std::io::stdout(),
        &serde_json::json!({"pages":pages,"error":null}),
    );
    true
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2::{rc::autoreleasepool, AnyThread};
    use objc2_foundation::{ns_string, NSArray, NSData, NSDictionary, NSSize};
    use objc2_pdf_kit::{PDFDisplayBox, PDFDocument};
    use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest};

    fn read(image: &NSData) -> Option<String> {
        let request = VNRecognizeTextRequest::new();
        if objc2::available!(macos = 11.0) {
            request.setRecognitionLanguages(&NSArray::from_slice(&[
                ns_string!("zh-Hans"),
                ns_string!("en-US"),
            ]));
        }
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            image,
            &NSDictionary::new(),
        );
        handler
            .performRequests_error(&NSArray::<VNRequest>::from_slice(&[&request]))
            .ok()?;
        let mut lines = Vec::new();
        for observation in request.results()?.iter() {
            if let Some(text) = observation.topCandidates(1).firstObject() {
                lines.push(text.string().to_string());
            }
        }
        Some(lines.join("\n"))
    }

    pub(super) fn extract(bytes: &[u8]) -> Option<Vec<String>> {
        if !objc2::available!(macos = 10.15) {
            return None;
        }
        autoreleasepool(|_| {
            let data = NSData::with_bytes(bytes);
            if !bytes.starts_with(b"%PDF-") {
                return Some(vec![read(&data)?]);
            }
            // SAFETY: PDFKit 在单线程子进程使用，保留文档和输入，逐页核对索引并固定缩略图尺寸。
            unsafe {
                let doc = PDFDocument::initWithData(PDFDocument::alloc(), &data)?;
                let count = doc.pageCount();
                if !(1..=super::MAX_PAGES).contains(&count) || doc.isLocked() {
                    return None;
                }
                (0..count)
                    .map(|i| {
                        let page = doc.pageAtIndex(i)?;
                        let image = page.thumbnailOfSize_forBox(
                            NSSize::new(1800., 1800.),
                            PDFDisplayBox::MediaBox,
                        );
                        let bitmap = image.TIFFRepresentation()?;
                        read(&bitmap)
                    })
                    .collect()
            }
        })
    }
}

#[cfg(windows)]
#[path = "ocr_windows.rs"]
mod platform;

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    pub(super) fn extract(_: &[u8]) -> Option<Vec<String>> {
        None
    }
}
