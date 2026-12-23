//! Extra historical snapshot for the installed editor. Both transitions
//! operate on the pinned 14-file test fixture and preserve both byte sets.
use super::{inventory, verify};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

type Sources = BTreeMap<String, Vec<u8>>;

fn read(root: &Path) -> Sources {
    assert!(root.is_absolute() && root.symlink_metadata().unwrap().is_dir());
    let mut files = Vec::new();
    inventory(root, root, &mut files);
    assert_eq!(files.len(), 14);
    files
        .into_iter()
        .map(|p| {
            let bytes = fs::read(root.join(&p)).unwrap();
            (p, bytes)
        })
        .collect()
}

pub(super) fn previous(root: &Path) -> Sources {
    assert!(root.is_absolute() && root.symlink_metadata().unwrap().is_dir());
    verify(root);
    let mut old = Sources::new();
    for (path, data) in read(root) {
        let mut key = path.clone();
        let mut text = String::from_utf8(data).unwrap();
        if path.starts_with("base/CommonModules/") {
            key = path.replacen("base/", "addon/", 1);
        }
        if path.starts_with("base/Documents/Order/Forms/Item") {
            key = path.replacen("Forms/Item", "Forms/Entry", 1);
            if path.ends_with("Item.xml") {
                text = text.replace("<Name>Item</Name>", "<Name>Entry</Name>");
            } else if path.ends_with("Module.bsl") {
                text = text.replace("Value = 1;", "Value = 0;");
            }
        }
        if path == "base/Documents/Order.xml" {
            text = text.replace("<Form>Item</Form>", "<Form>Entry</Form>");
        }
        if path == "addon/Documents/Order.xml" {
            text = text.replace("Срок поставки", "Прежний срок");
        }
        if path == "edt/Catalogs/EdtProducts/EdtProducts.mdo" {
            text = text.replace(
                "</md:Catalog>",
                "<comment>First edition</comment></md:Catalog>",
            );
        }
        assert!(old.insert(key, text.into_bytes()).is_none());
    }
    old
}

fn rotate(from: &Path, to: &Path) {
    for name in ["base", "addon", "edt"] {
        let source = from.join(name);
        let destination = to.join(name);
        assert!(source.symlink_metadata().unwrap().is_dir());
        assert_eq!(
            destination.symlink_metadata().unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        fs::rename(source, destination).unwrap();
    }
}

pub(super) fn transition(root: &Path, earlier: bool) {
    // Only a fresh fixture directory is eligible, never a repository.
    assert!(root.is_absolute() && root.symlink_metadata().unwrap().is_dir());
    let original = root.with_file_name("editor-pinned-input");
    let saved = root.with_file_name("editor-earlier-input");
    if earlier {
        let files = previous(root);
        fs::create_dir(&original).unwrap();
        rotate(root, &original);
        for (path, bytes) in files {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::File::create_new(file)
                .unwrap()
                .write_all(&bytes)
                .unwrap();
        }
        assert!(read(root) == previous(&original));
    } else {
        assert!(read(root) == previous(&original));
        fs::create_dir(&saved).unwrap();
        rotate(root, &saved);
        rotate(&original, root);
        verify(root);
        assert!(read(&saved) == previous(root));
    }
}
