//! 场景的种子数据入口，对应步骤 `seed-<名>`。
//!
//! 需要种子的场景建 `seed/<场景>.rs`，在下面加一行分支。用产品自己的函数写入，
//! 只用合成数据；不要造今天到期的跟进任务，它会弹出真实的系统通知。

mod s68;
mod s68f;
mod s68fup;
mod s68up;

use super::{fault, StepError};
use std::path::Path;

pub(super) fn run(name: &str, dir: &Path) -> Result<Option<String>, StepError> {
    match name {
        // s00 用它确认入口可用：打开业务库并返回结构版本。
        "probe" => {
            let db = crate::storage::open(dir.to_path_buf())
                .map_err(|_| fault("QA_SEED", "无法打开隔离数据库。"))?;
            let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
            Ok(Some(version.to_string()))
        }
        _ => match name.split_once('-') {
            Some(("s68", step)) => s68::run(step, dir),
            Some(("s68f", step)) => s68f::run(step, dir),
            Some(("s68fup", step)) => s68fup::run(step, dir),
            Some(("s68up", step)) => s68up::run(step, dir),
            _ => Err(fault("QA_SEED", "没有这个种子。")),
        },
    }
}
