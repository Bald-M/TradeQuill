//! 跨请求核对本次打开的业务库。备份可能来自同一库，任务、会话和租约编号都相同。
//! 文件只保存本次加载的随机编号，不随业务库备份。等密钥或模型时不占锁。

use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

const LOCK: &str = "workspace.lock";
const BUSY: &str = "无法锁定本机工作区，可能有其他窗口正在访问或替换数据，请稍后重试。";

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Workspace([u8; 16]);

impl Workspace {
    /// 从检查到读写结束都持有共享锁，避免另一进程在中间换库。
    pub(crate) fn read(dir: &Path) -> Result<(Self, File), String> {
        let mut file = crate::sources::access::open_lock(dir, LOCK).map_err(|_| BUSY)?;
        fs2::FileExt::try_lock_shared(&file).map_err(|_| BUSY)?;
        let mut id = [0; 16];
        // 首次写入中断时库还没移动。短编号以零补齐，下次替换将写入完整的新编号。
        let len = file.metadata().map_err(|_| BUSY)?.len().min(16) as usize;
        file.read_exact(&mut id[..len]).map_err(|_| BUSY)?;
        Ok((Self(id), file))
    }

    /// 恢复和手动加载在移动文件前换代。即使中途回滚，旧请求也不再提交。
    pub(crate) fn replacing(dir: &Path) -> Result<File, String> {
        let mut file = crate::sources::access::open_lock(dir, LOCK).map_err(|_| BUSY)?;
        fs2::FileExt::try_lock_exclusive(&file).map_err(|_| BUSY)?;
        file.write_all(uuid::Uuid::now_v7().as_bytes())
            .map_err(|_| BUSY)?;
        file.sync_data().map_err(|_| BUSY)?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_first_write_does_not_block_recovery() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(LOCK), [1, 2]).unwrap();
        let incomplete = Workspace::read(dir.path()).unwrap().0;
        drop(Workspace::replacing(dir.path()).unwrap());
        assert!(incomplete != Workspace::read(dir.path()).unwrap().0);
    }

    #[test]
    fn readers_share_one_workspace_and_block_replacement_until_they_finish() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let (before, first) = Workspace::read(dir).unwrap();
        let (again, second) = Workspace::read(dir).unwrap();
        assert!(before == again);
        drop(first);
        assert!(Workspace::replacing(dir).is_err());
        drop(second);
        let replacement = Workspace::replacing(dir).unwrap();
        assert!(Workspace::read(dir).is_err());
        drop(replacement);
        assert!(before != Workspace::read(dir).unwrap().0);
    }
}
