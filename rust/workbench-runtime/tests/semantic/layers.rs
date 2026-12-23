//! A target layer is explicit. A UUID in any other selected layer,
//! even under a different name, rules out an exclusive transfer.
use super::*;

fn catalog(edt: bool) -> Vec<(String, String)> {
    ["base", "addon", "third"]
        .map(|s| (s.into(), if edt { "edt" } else { "designer_xml" }.into()))
        .into()
}

fn history(edt: bool) -> Source {
    if !edt {
        let mut src = identity_sources();
        src.files.remove(ADDON);
        return src;
    }
    let mut src = Source::default();
    src.files.insert("base/Documents/Order/Order.mdo".into(),format!(
        r#"<md:Document xmlns:md="http://g5.1c.ru/v8/dt/metadata/mdclass" uuid="{DOCUMENT_ID}"><name>Order</name><forms uuid="{ITEM_ID}"><name>Item</name></forms></md:Document>"#));
    src.files
        .insert(FORM_MODULE.replace("Ext/Form/", ""), "// EDT".into());
    src
}

fn move_form(src: &mut Source, layer: &str) {
    let old = std::mem::take(&mut src.files);
    for (name, text) in old {
        if !name.starts_with("base/Documents/") {
            src.files.insert(name, text);
            continue;
        }
        src.files.insert(
            name.replacen("base/", &format!("{layer}/"), 1)
                .replace("Order", "Invoice")
                .replace("Item", "Edited"),
            text.replace("Order", "Invoice").replace("Item", "Edited"),
        );
    }
}

#[test]
fn follows_the_renamed_owner_and_form_once_in_either_selected_layer() {
    for edt in [false, true] {
        let dir = Temp::new();
        let layers = catalog(edt);
        let path = if edt {
            FORM_MODULE.replace("Ext/Form/", "")
        } else {
            FORM_MODULE.to_owned()
        };
        let mut request = identity_request(&dir, &layers);
        request.path = &path;
        let targets = ["addon", "third"];
        let mut src = history(edt);
        let (origin, _) = request
            .verify_layer_transfer(&mut src, None, false, None, &targets)
            .unwrap()
            .unwrap();
        assert_eq!((src.reads, src.closed), (src.files.len(), 1));
        request.snapshot = [4; 32];
        for layer in targets {
            let mut src = history(edt);
            move_form(&mut src, layer);
            src.reverse = true;
            let (moved, id) = request
                .verify_layer_transfer(&mut src, Some(&origin), true, Some(layer), &targets)
                .unwrap()
                .unwrap();
            assert_eq!((src.reads, src.closed), (src.files.len(), 1));
            assert_eq!(moved.object.uuid, ITEM_ID);
            assert_eq!(moved.owner.as_ref().unwrap().uuid, DOCUMENT_ID);
            assert_eq!(
                moved.path,
                path.replacen("base", layer, 1)
                    .replace("Order", "Invoice")
                    .replace("Item", "Edited")
            );
            assert_eq!(
                id,
                identity::Request {
                    path: &moved.path,
                    ..request
                }
                .verify_inputs(&mut src)
                .unwrap()
                .module_input_id
            );
        }
        let mut unmoved = history(edt);
        let (same, _) = request
            .verify_layer_transfer(&mut unmoved, Some(&origin), false, None, &targets)
            .unwrap()
            .unwrap();
        assert_eq!(same.path, path);
        assert!(!dir.image().exists());
    }
}

#[test]
fn refuses_copies_and_recreation_even_when_the_module_contents_match() {
    for edt in [false, true] {
        let dir = Temp::new();
        let layers = catalog(edt);
        let path = if edt {
            FORM_MODULE.replace("Ext/Form/", "")
        } else {
            FORM_MODULE.to_owned()
        };
        let mut request = identity_request(&dir, &layers);
        request.path = &path;
        let targets = ["addon", "third"];
        let origin = request.verify_inputs(&mut history(edt)).unwrap().identity;
        let mut copy = history(edt);
        move_form(&mut copy, "addon");
        copy.files.extend(history(edt).files);
        assert!(matches!(
            request.verify_layer_transfer(&mut copy, None, false, None, &targets),
            Err(Failure::InvalidSource)
        ));
        request.snapshot = [4; 32];
        for id in [ITEM_ID, DOCUMENT_ID] {
            let mut src = history(edt);
            move_form(&mut src, "addon");
            for text in src.files.values_mut() {
                *text = text.replace(id, "61c06cc2-bc9a-4aa5-b225-8658add14000");
            }
            assert!(matches!(
                request.verify_layer_transfer(
                    &mut src,
                    Some(&origin),
                    true,
                    Some("addon"),
                    &targets
                ),
                Err(Failure::InvalidSource)
            ));
        }
        for duplicate in ["base", "third"] {
            let mut src = history(edt);
            move_form(&mut src, "addon");
            let mut retained = history(edt);
            move_form(&mut retained, duplicate);
            src.files.extend(retained.files);
            assert!(matches!(
                request.verify_layer_transfer(
                    &mut src,
                    Some(&origin),
                    true,
                    Some("addon"),
                    &targets
                ),
                Err(Failure::InvalidSource)
            ));
        }
    }
}

#[test]
fn rejects_role_changes_wrong_layers_corrupt_peers_and_revocation() {
    let dir = Temp::new();
    let layers = catalog(false);
    let mut request = identity_request(&dir, &layers);
    request.path = "base/Documents/Order/Ext/ObjectModule.bsl";
    let mut initial = history(false);
    initial
        .files
        .insert(request.path.into(), "// object".into());
    let origin = request.verify_inputs(&mut initial).unwrap().identity;
    request.snapshot = [4; 32];
    let verify = |s: &mut Source, destination: &str| {
        request.verify_layer_transfer(
            s,
            Some(&origin),
            true,
            Some(destination),
            &["addon", "third"],
        )
    };
    move_form(&mut initial, "addon");
    assert!(matches!(
        verify(&mut initial, "base"),
        Err(Failure::InvalidQuery)
    ));
    assert!(matches!(
        verify(&mut initial, "third"),
        Err(Failure::InvalidSource)
    ));
    let key = "addon/Documents/Invoice/Ext/ObjectModule.bsl";
    let code = initial.files.remove(key).unwrap();
    let manager = key.replace("ObjectModule", "ManagerModule");
    initial.files.insert(manager.clone(), code);
    assert!(matches!(
        verify(&mut initial, "addon"),
        Err(Failure::InvalidSource)
    ));
    let code = initial.files.remove(&manager).unwrap();
    initial.files.insert(key.into(), code);
    initial.corrupt_path = Some(API.into());
    assert!(verify(&mut initial, "addon").is_err());
    initial.corrupt_path = None;
    initial.exit_error = true;
    assert!(matches!(
        verify(&mut initial, "addon"),
        Err(Failure::Access)
    ));
    initial.exit_error = false;
    initial.cancel = true;
    assert!(matches!(
        verify(&mut initial, "addon"),
        Err(Failure::Cancelled)
    ));
    initial.cancel = false;
    assert!(verify(&mut initial, "addon").unwrap().is_some());
}
