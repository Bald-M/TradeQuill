//! 物流费率的桌面边界。前端只持有原件预览编号；身份取自系统凭据库。
mod ocr;
#[cfg(test)]
pub(crate) mod tests;
mod xlsx;

use crate::{
    ai::{NamedKeyring, SecretStore},
    app_data_dir, catalog, storage,
};
use amazon_ops::{
    rates::{self, Error, OwnerStore, Revision, Source},
    Actor,
};
use base64::{engine::general_purpose::STANDARD, Engine};
pub(crate) use ocr::maybe_run_worker;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Write},
    path::Path,
    sync::{Arc, Mutex},
};
use tauri_plugin_dialog::DialogExt;

type Response<T> = Result<T, Error>;
const MAX_BYTES: usize = 5 * 1024 * 1024;
pub(crate) const OWNER: Keychain<NamedKeyring> = Keychain(NamedKeyring {
    service: "com.tradequill.desktop.rate-owner",
});

pub(crate) struct Keychain<S>(S);

impl<S: SecretStore> OwnerStore for Keychain<S> {
    fn register(&self, id: &str) -> Result<String, String> {
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).map_err(|_| "无法初始化本机凭据。")?;
        let secret = STANDARD.encode(random);
        self.0.set(id, &secret)?;
        Ok(format!("{:x}", Sha256::digest(secret)))
    }
    fn identity(&self, id: &str) -> Result<Option<String>, String> {
        Ok(self
            .0
            .get(id)?
            .map(|secret| format!("{:x}", Sha256::digest(secret))))
    }
}

fn fail(message: &'static str) -> Error {
    Error::new("rate_source_invalid", message)
}
fn unavailable() -> Error {
    Error::new("rate_unavailable", "无法访问本机费率库，请稍后重试。")
}
fn expired() -> Error {
    Error::new("preview_expired", "预览已失效，请重新选择文件。")
}
fn check_pasted(text: &str) -> Response<()> {
    if text.trim().is_empty() || text.len() > 64 * 1024 {
        return Err(fail("请填写 64 KiB 内的原文或费率来源。"));
    }
    Ok(())
}

pub(crate) async fn task<T: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&mut rusqlite::Connection) -> Response<T> + Send + 'static,
) -> Response<T> {
    let dir = app_data_dir(&app).map_err(|_| unavailable())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _access = storage::shared_access().map_err(|_| unavailable())?;
        operation(&mut storage::open(dir).map_err(|_| unavailable())?)
    })
    .await
    .map_err(|_| unavailable())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Inspection {
    tool: &'static str,
    sheet: Option<xlsx::Sheet>,
    text: Option<String>,
    image: Option<String>,
    warning: Option<&'static str>,
}

fn extension(name: &str) -> Response<String> {
    if name.chars().count() > 200
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err(fail("原件文件名无效。"));
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "xlsx" | "pdf" | "txt"
    ) {
        return Err(fail("请选择 .xlsx、PNG、JPEG、PDF 或 UTF-8 文本。"));
    }
    Ok(ext)
}

fn inspect(name: &str, bytes: &[u8]) -> Response<Inspection> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(fail("请选择非空且不超过 5 MiB 的原件。"));
    }
    let ext = extension(name)?;
    let mut view = Inspection {
        tool: "text",
        sheet: None,
        text: None,
        image: None,
        warning: None,
    };
    match ext.as_str() {
        "txt" => {
            view.text = Some(Source::check_text(bytes)?.to_owned());
            return Ok(view);
        }
        "xlsx" => {
            view.tool = "xlsx";
            view.sheet = Some(xlsx::parse(bytes)?);
            return Ok(view);
        }
        "pdf" => {
            if !bytes.starts_with(b"%PDF-") {
                return Err(fail("文件内容与 PDF 格式不符。"));
            }
            view.tool = "pdf";
            let pages = catalog::parse_pdf_bounded(bytes.to_vec(), catalog::PdfUse::RateOriginal)
                .map_err(|_| {
                fail("PDF 校验失败，请确认文件完整、未加密且为 1–100 页，或换用其他原件。")
            })?;
            if pages.iter().all(|page| !page.text.is_empty()) {
                view.text = Some(
                    pages
                        .into_iter()
                        .map(|p| p.text)
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            } else {
                view.tool = "pdfOcr";
                view.text = ocr::recognize(bytes);
            }
        }
        _ => {
            let format = if ext == "png" {
                image::ImageFormat::Png
            } else {
                image::ImageFormat::Jpeg
            };
            let (w, h) = image::ImageReader::with_format(Cursor::new(bytes), format)
                .into_dimensions()
                .map_err(|_| fail("无法读取图片，请检查原件格式。"))?;
            if u64::from(w) * u64::from(h) > 25_000_000 {
                return Err(fail("图片像素过多，请缩小后重试。"));
            }
            // 文件头可读不代表原件可以打开。限制解码内存后再校验完整图像。
            let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(200 * 1024 * 1024);
            reader.limits(limits);
            reader
                .decode()
                .map_err(|_| fail("图片损坏或过大，请换用清晰、完整的原件。"))?;
            view.tool = "image";
            view.image = Some(format!(
                "data:{};base64,{}",
                format.to_mime_type(),
                STANDARD.encode(bytes)
            ));
            view.text = ocr::recognize(bytes);
        }
    }
    if view
        .text
        .as_deref()
        .is_none_or(|s| s.trim().is_empty() || s.len() > 256 * 1024)
    {
        view.text = None;
        view.tool = "manual";
        view.warning =
            Some("未能完整提取文字。请对照原件手录，或换用清晰图片、5 页以内扫描件或含文字 PDF。");
    }
    Ok(view)
}

#[derive(Serialize)]
pub(crate) struct Prepared {
    token: String,
    #[serde(flatten)]
    view: Inspection,
}

/// 最近一次选择的原件，只留在内存里。
struct Preview {
    token: String,
    source: Source,
    /// 本机提取的文字，交给模型识别时用。表格和认不出文字的原件没有。
    text: Option<String>,
}

#[derive(Default, Clone)]
pub(crate) struct Previews(Arc<Mutex<Option<Preview>>>);

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Original {
    Text {
        text: String,
    },
    File {
        token: String,
        mapping: Option<rates::Mapping>,
    },
}

impl Previews {
    fn prepare(&self, name: String, bytes: Vec<u8>) -> Response<Prepared> {
        let view = inspect(&name, &bytes)?;
        let token = uuid::Uuid::now_v7().to_string();
        let source = Source {
            name,
            tool: view.tool.into(),
            content: bytes,
            mapping: None,
        };
        *self.0.lock().map_err(|_| unavailable())? = Some(Preview {
            token: token.clone(),
            source,
            text: view.text.clone(),
        });
        Ok(Prepared { token, view })
    }
    /// 交给模型识别的文字：用户粘贴的原文，或选择文件时提取的。不消耗预览。
    pub(crate) fn text(&self, original: &Original) -> Response<String> {
        let text = match original {
            Original::Text { text } => Some(text.clone()),
            Original::File { token, .. } => {
                let guard = self.0.lock().map_err(|_| unavailable())?;
                let preview = guard.as_ref().filter(|preview| preview.token == *token);
                let preview = preview.ok_or_else(expired)?;
                // 写入时会被拒绝的原件，不必发送。
                preview.source.validate()?;
                preview.text.clone()
            }
        };
        let text = text.filter(|text| !text.trim().is_empty()).ok_or_else(|| {
            Error::new(
                "text_missing",
                "没有可发送的文字，请粘贴报价原文，或换用能提取出文字的原件。",
            )
        })?;
        if matches!(original, Original::Text { .. }) {
            check_pasted(&text)?;
        }
        Source::check_text(text.as_bytes())?;
        Ok(text)
    }
    /// 领取与写入串行化。失败后同一份预览可以重试，成功后其他并发请求不能再用它。
    pub(crate) fn with_original<T>(
        &self,
        original: Original,
        save: impl FnOnce(Source) -> Response<T>,
    ) -> Response<T> {
        match original {
            Original::Text { text } => {
                check_pasted(&text)?;
                save(Source {
                    name: "报价原文.txt".into(),
                    content: text.into_bytes(),
                    tool: "text".into(),
                    mapping: None,
                })
            }
            Original::File { token, mapping } => {
                let mut guard = self.0.lock().map_err(|_| unavailable())?;
                let preview = guard.as_ref().filter(|preview| preview.token == token);
                let source = &preview.ok_or_else(expired)?.source;
                let saved = save(Source {
                    name: source.name.clone(),
                    content: source.content.clone(),
                    tool: source.tool.clone(),
                    mapping,
                })?;
                *guard = None;
                Ok(saved)
            }
        }
    }
    fn release(&self, token: &str) -> Response<()> {
        let mut guard = self.0.lock().map_err(|_| unavailable())?;
        if guard.as_ref().is_some_and(|preview| preview.token == token) {
            *guard = None;
        }
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn list_ops_rates(app: tauri::AppHandle) -> Response<rates::Library> {
    task(app, |db| {
        rates::library(db, &OWNER, chrono::Local::now().date_naive())
    })
    .await
}

#[tauri::command]
pub(crate) async fn list_ops_rate_page(
    app: tauri::AppHandle,
    query: rates::PageQuery,
) -> Response<rates::RatePage> {
    task(app, move |db| {
        rates::rate_page(db, chrono::Local::now().date_naive(), query)
    })
    .await
}

#[tauri::command]
pub(crate) async fn bind_ops_rate_owner(app: tauri::AppHandle) -> Response<()> {
    task(app, |db| rates::bind(db, &Actor::local_human(), &OWNER)).await
}

#[tauri::command]
pub(crate) async fn preview_ops_rate_file(
    previews: tauri::State<'_, Previews>,
    name: String,
    base64: String,
) -> Response<Prepared> {
    let state = previews.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if base64.len() > MAX_BYTES.div_ceil(3) * 4 {
            return Err(fail("原件不能超过 5 MiB。"));
        }
        let bytes = STANDARD
            .decode(base64)
            .map_err(|_| fail("原件编码无效，请重新选择。"))?;
        state.prepare(name, bytes)
    })
    .await
    .map_err(|_| unavailable())?
}

#[tauri::command]
pub(crate) async fn release_ops_rate_file(
    previews: tauri::State<'_, Previews>,
    token: String,
) -> Response<()> {
    previews.release(&token)
}

#[tauri::command]
pub(crate) async fn submit_ops_rates(
    app: tauri::AppHandle,
    previews: tauri::State<'_, Previews>,
    original: Original,
    drafts: Vec<rates::Draft>,
) -> Response<Vec<Revision>> {
    let state = previews.inner().clone();
    task(app, move |db| {
        state.with_original(original, |source| {
            rates::submit(db, &Actor::local_human(), source, drafts)
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn revise_ops_rate(
    app: tauri::AppHandle,
    revision: Revision,
    draft: rates::Draft,
) -> Response<Revision> {
    task(app, move |db| {
        rates::revise(db, &Actor::local_human(), &revision, draft)
    })
    .await
}

#[tauri::command]
pub(crate) async fn retire_legacy_ops_rate(
    app: tauri::AppHandle,
    revision: Revision,
    action: rates::LegacyAction,
) -> Response<()> {
    task(app, move |db| {
        rates::retire_legacy(db, &Actor::local_human(), &OWNER, &revision, action)
    })
    .await
}

#[tauri::command]
pub(crate) async fn confirm_ops_rate(app: tauri::AppHandle, revision: Revision) -> Response<()> {
    task(app, move |db| {
        rates::confirm(db, &Actor::local_human(), &OWNER, &revision)
    })
    .await
}

#[tauri::command]
pub(crate) async fn inspect_ops_rate_original(
    app: tauri::AppHandle,
    source_id: String,
) -> Response<Inspection> {
    let source = task(app, move |db| rates::original_bytes(db, &source_id)).await?;
    tauri::async_runtime::spawn_blocking(move || inspect(&source.name, &source.content))
        .await
        .map_err(|_| unavailable())?
}

#[tauri::command]
pub(crate) async fn export_ops_rate_original(
    app: tauri::AppHandle,
    source_id: String,
) -> Response<bool> {
    let source = task(app.clone(), move |db| rates::original_bytes(db, &source_id)).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let ext = extension(&source.name)?;
        let Some(chosen) = app
            .dialog()
            .file()
            .set_title("另存报价原件")
            .add_filter("报价原件", &[&ext])
            .set_file_name(&source.name)
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = chosen.into_path().map_err(|_| fail("请选择本机文件夹。"))?;
        if path
            .extension()
            .is_none_or(|name| !name.eq_ignore_ascii_case(&ext))
        {
            return Err(fail("请保留原件的文件扩展名。"));
        }
        let save_error = |_: std::io::Error| {
            Error::new(
                "source_export_failed",
                "保存失败，请选择有写入权限的位置和新的文件名。",
            )
        };
        let mut copy = tempfile::NamedTempFile::new_in(path.parent().ok_or_else(unavailable)?)
            .map_err(save_error)?;
        copy.write_all(&source.content).map_err(save_error)?;
        copy.persist_noclobber(path)
            .map_err(|e| save_error(e.error))?;
        Ok(true)
    })
    .await
    .map_err(|_| unavailable())?
}

#[tauri::command]
pub(crate) async fn preview_ops_rate_impact(
    app: tauri::AppHandle,
    request: rates::ImpactRequest,
) -> Response<rates::Preview> {
    task(app, move |db| rates::impact(db, &request)).await
}

#[tauri::command]
pub(crate) async fn recalculate_ops_rates(
    app: tauri::AppHandle,
    request: rates::ImpactRequest,
    token: String,
) -> Response<Vec<String>> {
    task(app, move |db| {
        rates::recalculate(db, &Actor::local_human(), &request, &token)
    })
    .await
}
