//! 商品档案的桌面接口（#170）。写入以本机操作人身份执行，日期按本机日历。
use amazon_ops::{
    products::{self, Error, Revision},
    Actor,
};
use rusqlite::Connection;

use crate::{app_data_dir, storage};

type Response<T> = Result<T, Error>;

fn unavailable() -> Error {
    Error::new("product_unavailable", "无法访问本机商品档案，请稍后重试。")
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

async fn task<T: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&mut Connection) -> Response<T> + Send + 'static,
) -> Response<T> {
    let dir = app_data_dir(&app).map_err(|_| unavailable())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _access = storage::shared_access().map_err(|_| unavailable())?;
        operation(&mut storage::open(dir).map_err(|_| unavailable())?)
    })
    .await
    .map_err(|_| unavailable())?
}

/// 在一个事务内读取，列表、计数和名称取自同一时刻。
async fn read<T: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&Connection) -> Response<T> + Send + 'static,
) -> Response<T> {
    task(app, |db| operation(&*db.transaction()?)).await
}

#[tauri::command]
pub(crate) async fn list_ops_products(
    app: tauri::AppHandle,
    query: products::PageQuery,
) -> Response<products::ProductPage> {
    read(app, |db| products::page(db, query, today())).await
}

#[tauri::command]
pub(crate) async fn get_ops_product(
    app: tauri::AppHandle,
    style_id: String,
) -> Response<products::StyleDetail> {
    read(app, move |db| products::detail(db, &style_id)).await
}

#[tauri::command]
pub(crate) async fn lookup_ops_product_code(
    app: tauri::AppHandle,
    code: products::Code,
    on: String,
) -> Response<products::Lookup> {
    let on = products::date(&on, "on", "日期")?;
    read(app, move |db| products::lookup(db, code, on)).await
}

#[tauri::command]
pub(crate) async fn save_ops_product_owner(
    app: tauri::AppHandle,
    input: products::OwnerInput,
) -> Response<Revision> {
    task(app, |db| {
        products::save_owner(db, &Actor::local_human(), input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_ops_style(
    app: tauri::AppHandle,
    input: products::StyleInput,
) -> Response<Revision> {
    task(app, |db| {
        products::save_style(db, &Actor::local_human(), input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_ops_variant(
    app: tauri::AppHandle,
    input: products::VariantInput,
) -> Response<Revision> {
    task(app, |db| {
        products::save_variant(db, &Actor::local_human(), input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn bind_ops_product_code(
    app: tauri::AppHandle,
    input: products::BindInput,
) -> Response<Revision> {
    task(app, |db| {
        products::bind_code(db, &Actor::local_human(), input, today())
    })
    .await
}

#[tauri::command]
pub(crate) async fn correct_ops_product_code(
    app: tauri::AppHandle,
    input: products::CorrectInput,
) -> Response<Revision> {
    task(app, |db| {
        products::correct_code(db, &Actor::local_human(), input, today())
    })
    .await
}

#[tauri::command]
pub(crate) async fn end_ops_product_code(
    app: tauri::AppHandle,
    input: products::EndInput,
) -> Response<()> {
    task(app, |db| {
        products::end_code(db, &Actor::local_human(), input, today())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn errors_omit_keys_that_do_not_apply() {
        assert_eq!(
            json!(unavailable()),
            json!({ "code": "product_unavailable", "message": "无法访问本机商品档案，请稍后重试。" })
        );
        assert_eq!(
            json!(products::date("2026-2-1", "on", "日期").unwrap_err()),
            json!({ "code": "product_invalid", "field": "on",
                "message": "请填写有效的日期，格式为 YYYY-MM-DD。" })
        );
    }
}
