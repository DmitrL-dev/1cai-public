//! Git plumbing for exclusively created test histories. No checkout or hooks.
use std::{
    env, fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

pub(crate) struct Fixture {
    pub(crate) git: PathBuf,
    pub(crate) root: PathBuf,
}

impl Fixture {
    pub(crate) fn run(&self, args: &[&str], data: &[u8]) -> String {
        let mut cmd = Command::new(&self.git);
        cmd.current_dir(&self.root).env_clear();
        for key in ["SystemRoot", "WINDIR", "TEMP", "TMP", "PATH"] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let mut child = cmd
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.root.join(".git/no-global"))
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_DATE", "2024-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2024-01-01T00:00:00Z")
            .args([
                "--no-pager",
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "user.name=Rentgen fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "Git fixture step {}", args[0]);
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    pub(crate) fn commit(&self, parent: Option<&str>) -> String {
        let tree = self.run(&["write-tree"], &[]);
        let mut args = vec!["commit-tree", &tree, "-m", "Synthetic editor input"];
        if let Some(parent) = parent {
            args.extend(["-p", parent]);
        }
        let id = self.run(&args, &[]);
        assert_eq!(id.len(), 40);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
        id
    }

    pub(crate) fn stage(&self, name: &str, data: &[u8]) {
        let blob = self.run(&["hash-object", "-w", "--stdin"], data);
        self.run(
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{blob},{name}"),
            ],
            &[],
        );
    }

    pub(crate) fn init(&self) {
        assert!(self.root.is_absolute() && self.git.is_absolute() && self.git.is_file());
        assert!(self.root.symlink_metadata().unwrap().is_dir());
        // Exclusive creation, no existing checkout can be reinitialized.
        fs::create_dir(self.root.join(".git")).unwrap();
        self.run(
            &[
                "init",
                "--quiet",
                "--template=",
                "--object-format=sha1",
                "--initial-branch=fixture",
            ],
            &[],
        );
    }
    pub(crate) fn finish(&self, tip: &str) {
        self.run(&["update-ref", "refs/heads/fixture", tip, ""], &[]);
        assert_eq!(self.run(&["rev-parse", "HEAD"], &[]), tip);
    }
}
