//! s170：个人业务的对照数据。编号、名称和货号故意取得和商品档案里一样。

use super::super::{logged, StepError};
use crate::storage::{commerce, save_customer};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::path::Path;

pub(super) fn personal(dir: &Path) -> Result<Option<String>, StepError> {
    write(dir).map_err(logged("QA_SEED", "无法写入个人业务数据。"))?;
    Ok(None)
}

fn write(dir: &Path) -> Result<(), String> {
    fn input<T: DeserializeOwned>(value: Value) -> Result<T, String> {
        serde_json::from_value(value).map_err(|error| error.to_string())
    }
    let dir = || dir.to_path_buf();
    let customer = json!({
        "id": null, "name": "示例客户", "company": "示例贸易", "email": "", "phone": "",
        "country": "示例国家", "source": "合成样例", "notes": "",
    });
    save_customer(dir(), input(customer)?)?;
    let product = json!({
        "id": null, "code": "SAMPLE-A", "name": "个人示例产品", "unit": "件",
        "parameters": [{ "name": "颜色", "value": "红" }], "moq": "100",
        "leadDaysMin": 15, "leadDaysMax": 20, "leadTimeNote": "确认订单后",
        "notes": "个人业务的内部备注", "archived": false,
    });
    let product = commerce::save_product(dir(), input(product)?)?;
    let supplier = json!({
        "id": null, "name": "示例厂甲", "contact": "示例联系人", "email": "", "phone": "",
        "address": "示例地址", "notes": "个人业务的供应商备注", "archived": false,
    });
    let supplier = commerce::save_supplier(dir(), input(supplier)?)?;
    let offer = json!({
        "id": null, "productId": product, "supplierId": supplier, "supplierCode": "F-100",
        "price": "12.5", "currency": "CNY", "quotedOn": "2026-01-05", "moq": "200",
        "leadDaysMin": 10, "leadDaysMax": 12, "notes": "", "active": true,
    });
    commerce::save_offer(dir(), input(offer)?)?;
    Ok(())
}
