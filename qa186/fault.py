"""Build-only fixture on a disposable Windows runner. Never publish this installer."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
assert os.environ.get("GITHUB_REF") == "refs/heads/codex/186-windows-qa"
assert os.environ.get("SCENE") == "transient"
repo = Path.cwd()
app = repo / "src-tauri"
manifest = app / "Cargo.toml"
lock = app / "Cargo.lock"
ref = subprocess.check_output(["git","rev-parse","HEAD"], text=True).strip()
assert ref == os.environ["QA_RELEASE_COMMIT"]
locked = tomllib.loads(lock.read_text(encoding="utf-8"))
dep = next(p for p in locked["package"] if p["name"] == "tauri-plugin-notification")
assert dep["version"] == "2.3.3"
name = f"{dep['name']}-{dep['version']}"
home = Path(os.environ.get("CARGO_HOME", str(Path.home()/".cargo")))
candidates = list((home/"registry/src").glob("*/"+name))
assert len(candidates) == 1
cached = candidates[0]
archive = home/"registry/cache"/cached.parent.name/(name+".crate")
assert hashlib.sha256(archive.read_bytes()).hexdigest() == dep["checksum"]
plugin = repo.parent / "fault-fixture"
shutil.copytree(cached, plugin)
command = plugin/"src/commands.rs"
source = command.read_text(encoding="utf-8")
anchor = "    let mut builder = notification.builder();"
assert source.count(anchor) == 1
assert "pub(crate) async fn notify<R: Runtime>" in source[:source.index(anchor)]
injected = """    #[cfg(debug_assertions)]
    {
        use std::io::Write;
        use std::time::Duration;
        static FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        let root = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("QA186-notify-test");
        let mut log = std::fs::OpenOptions::new().append(true).create(true).open(root.join("commands.txt"))?;
        if FIRST.swap(false, std::sync::atomic::Ordering::SeqCst) {
            writeln!(log, "received")?;
            if root.join("barrier").exists() {
                let signal = root.join("reject-now");
                tauri::async_runtime::spawn_blocking(move || {
                    for _ in 0..900 {
                        if signal.exists() { break; }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }).await.expect("test probe");
            }
            writeln!(log, "rejected")?;
            return Err(std::io::Error::other("QA186 simulated transient notification failure").into());
        }
        writeln!(log, "submitted")?;
    }
"""
command.write_text(source.replace(anchor,injected+anchor),encoding="utf-8")
old = 'tauri-plugin-notification = "=2.3.3"'
new = 'tauri-plugin-notification = { version = "=2.3.3", path = "../../fault-fixture" }'
text = manifest.read_text(encoding="utf-8")
assert text.count(old)==1
manifest.write_text(text.replace(old,new), encoding="utf-8")
subprocess.run(["cargo","metadata","--manifest-path","src-tauri/Cargo.toml","--offline","--format-version","1","--filter-platform","x86_64-pc-windows-msvc"], check=True, stdout=subprocess.DEVNULL)
after = tomllib.loads(lock.read_text(encoding="utf-8"))
assert sorted((p['name'],p['version']) for p in locked['package']) == sorted((p['name'],p['version']) for p in after['package'])
changed = set(subprocess.check_output(["git","diff","--name-only"],text=True).splitlines())
assert changed <= {"src-tauri/Cargo.toml","src-tauri/Cargo.lock"}
print(json.dumps(dict(release=ref,plugin=name,original_crate=dep['checksum'],fixture_sha256=hashlib.sha256(command.read_bytes()).hexdigest(),app_source_changes=False)))
