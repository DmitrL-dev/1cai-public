use rentgen_workbench_runtime::{digest, semantic::*};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Corpus {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
}
impl Corpus {
    pub fn walk(&mut self, root: &Path, all_xml: bool) {
        assert!(root.symlink_metadata().unwrap().is_dir());
        for item in fs::read_dir(root).unwrap() {
            let item = item.unwrap();
            let path = item.path();
            let kind = item.file_type().unwrap();
            if kind.is_dir() {
                self.walk(&path, all_xml);
                continue;
            }
            assert!(kind.is_file());
            let name = path
                .strip_prefix(&self.root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            if name.ends_with(".bsl")
                || name == "base/Configuration.xml"
                || name.ends_with("/Ext/Form.xml")
                || name.ends_with("/Form.form")
                || (name.ends_with(".xml") && (all_xml || name.split('/').count() == 3))
                || name.ends_with(".mdo")
            {
                assert!(item.metadata().unwrap().len() <= 16 * 1024 * 1024);
                let bytes = fs::read(path).unwrap();
                self.entries.push(Entry {
                    path: name,
                    sha: digest(&bytes),
                    size: bytes.len(),
                });
            }
        }
    }
}
impl Capture for Corpus {
    fn authorize(&mut self) -> Result<()> {
        Ok(())
    }
    fn inventory(&mut self) -> Result<Vec<Entry>> {
        Ok(self.entries.clone())
    }
    fn read(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        Ok(fs::read(self.root.join(&entry.path))?)
    }
}
