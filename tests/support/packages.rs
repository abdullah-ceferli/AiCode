use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

pub struct Sandbox(pub PathBuf);

impl Sandbox {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "pkg-{}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    pub fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }
    pub fn json(&self, path: &str) -> Value {
        serde_json::from_str(&self.read(path)).unwrap()
    }
    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_aicode"));
        c.current_dir(&self.0).args(args);
        c
    }
    fn invoke(&self, args: &[&str], ok: bool) -> Value {
        let res = self.command(args).output().unwrap();
        let value: Value =
            serde_json::from_slice(&res.stdout).unwrap_or_else(|_| panic!("{args:?} {res:?}"));
        assert_eq!(res.status.success(), ok, "{args:?} {value}");
        assert_eq!(value["ok"], ok);
        value
    }
    pub fn ok(&self, args: &[&str]) -> Value {
        self.invoke(args, true)
    }
    pub fn error(&self, args: &[&str], code: &str) {
        let result = self.invoke(args, false);
        assert_eq!(result["error"]["code"], code, "{args:?} {result}");
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        if self.0.parent()
            == Some(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("target")
                    .as_path(),
            )
            && self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("pkg-")
            && self.0.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}
