//! 同一数据目录可能由多个桌面进程打开。两把锁相互独立，联网时仍能撤销授权。
use super::{budget, clear_credential, set_credential, status};
use crate::{agents::store, ai::SecretStore};
use amazon_ops::tools::ToolError;
use std::{
    fs::{File, OpenOptions},
    path::Path,
};

const QUERY_LOCK: &str = "source-query.lock";

pub(crate) fn open_lock(dir: &Path, name: &str) -> std::io::Result<File> {
    std::fs::create_dir_all(dir)?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(name))
}

fn lock(dir: &Path, name: &str) -> Result<File, ToolError> {
    let file = open_lock(dir, name).map_err(|_| ToolError::unavailable())?;
    fs2::FileExt::lock_exclusive(&file).map_err(|_| ToolError::unavailable())?;
    Ok(file)
}

/// 从查缓存前持有到证据落库。进程退出时由操作系统释放，不依赖删除锁文件。
pub fn query_lock(dir: &Path) -> Result<File, ToolError> {
    lock(dir, QUERY_LOCK)
}

/// 另一实例可能正在等待扣次回执。不能在它保存证据之前替换整个业务库。
pub fn before_replacement(dir: &Path) -> Result<File, String> {
    const FAILED: &str = "无法锁定本机工作区，本机数据未改动。";
    let file = open_lock(dir, QUERY_LOCK).map_err(|_| FAILED)?;
    fs2::FileExt::try_lock_exclusive(&file).map_err(|error| {
        if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
            "正在查询卖家精灵或替换数据，请稍后重新选择文件。本机数据未改动。"
        } else {
            FAILED
        }
    })?;
    Ok(file)
}

pub fn settings_lock(dir: &Path) -> Result<File, ToolError> {
    lock(dir, "source-settings.lock")
}

pub fn save_policy(
    dir: &Path,
    keys: &dyn SecretStore,
    input: budget::Policy,
) -> Result<budget::Usage, ToolError> {
    let _settings = settings_lock(dir)?;
    if input.enabled && !status(keys).credential_stored {
        return Err(ToolError::new(
            "source_credential_missing",
            "请先保存卖家精灵授权，再启用联网。",
        ));
    }
    budget::save(&mut store::open(dir)?, input)
}

pub fn update_credential(
    dir: &Path,
    keys: &dyn SecretStore,
    key: Option<&str>,
) -> Result<(), String> {
    let _settings = settings_lock(dir).map_err(|e| e.message.to_string())?;
    // 等待钥匙串时不占用数据库事务。即使用户取消或进程退出，旧授权也不能自动启用。
    budget::disable(&store::open(dir)?).map_err(|e| e.message.to_string())?;
    match key {
        Some(value) => set_credential(keys, value),
        None => clear_credential(keys),
    }
}
