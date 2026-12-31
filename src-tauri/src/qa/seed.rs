//! 场景的种子数据入口，对应步骤 `seed-<名>`。
//!
//! 需要种子的场景建 `seed/<场景>.rs`，在下面加一行分支。用产品自己的函数写入，
//! 只用合成数据；不要造今天到期的跟进任务，它会弹出真实的系统通知。

mod s168;
mod s168up;
mod s170;
mod s170up;
mod s61;
mod s70a;
mod s70b;
mod s70bup;
mod s70c;
mod s70cq;
mod s70cup;
mod s70up;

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
        "s170" => s170::personal(dir),
        _ => match name.split_once('-') {
            Some(("s70a", step)) => s70a::run(step, dir),
            Some(("s70b", step)) => s70b::run(step, dir),
            Some(("s70bup", step)) => s70bup::run(step, dir),
            Some(("s70c", step)) => s70c::run(step, dir),
            Some(("s70cq", step)) => s70cq::run(step, dir),
            Some(("s70cup", step)) => s70cup::run(step, dir),
            Some(("s70up", step)) => s70up::run(step, dir),
            Some(("s168", step)) => s168::run(step, dir),
            Some(("s168up", step)) => s168up::run(step, dir),
            Some(("s170up", step)) => s170up::run(step, dir),
            Some(("s61", step)) => s61::run(step, dir),
            _ => Err(fault("QA_SEED", "没有这个种子。")),
        },
    }
}
