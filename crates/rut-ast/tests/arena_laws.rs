//! The handle laws — the capsule stays `Send + Sync` and an
//! `AnyHandle` downcasts by kind first, observed through the public
//! `Doc`/`Ast` doors.

use rut_ast::{AnyHandle, Doc, ImportNode, Interner, ModuleNode, NodeKindId};

#[test]
fn ast_is_send_sync() {
    // the index is plain data — the capsule stays Send + Sync
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<rut_ast::Ast>();
    assert_send_sync::<AnyHandle>();
}

#[test]
fn any_handle_downcasts_by_kind_first() {
    // real handles from a parsed document: the module root and an
    // import edge — each address names one kind, and its downcast
    // finds it
    let doc = Doc::parse(
        "import { bar } from \"foo\";\n".to_string(),
        &mut Interner::new(),
    );
    let ast = doc.ast();
    let module = ast.root();
    let module_any = module.any();
    let import_any = ast.node_at(0).expect("the import edge starts at byte 0");
    assert!(
        import_any.is::<ImportNode>(),
        "got {}",
        import_any.kind_name()
    );
    let import_h = import_any
        .downcast::<ImportNode>()
        .expect("the kind matches");
    assert_eq!(import_h.any(), import_any);
    assert_eq!(
        import_any.downcast::<ModuleNode>(),
        None,
        "never the wrong arena"
    );

    assert_eq!(module_any.downcast::<ModuleNode>(), Some(module));
    assert_eq!(
        module_any.downcast::<ImportNode>(),
        None,
        "never the wrong arena"
    );
    assert!(module_any.is::<ModuleNode>());
    assert!(!module_any.is::<ImportNode>());
    assert_eq!(AnyHandle::from(module), module_any);
    assert_eq!(module_any.kind, NodeKindId::Module);
    assert_eq!(import_any.kind, NodeKindId::Import);
    assert_eq!(module_any.kind_name(), "Module");
    assert_eq!(import_any.kind_name(), "Import");

    // two real kinds, same slot index — the kind is the only
    // difference the address carries
    let ai = AnyHandle {
        kind: NodeKindId::Module,
        idx: 3,
    };
    let ao = AnyHandle {
        kind: NodeKindId::Import,
        idx: 3,
    };
    assert_eq!(ai.downcast::<ModuleNode>().map(|h| h.index()), Some(3));
    assert_eq!(ai.downcast::<ImportNode>(), None, "never the wrong arena");
    assert_eq!(ao.downcast::<ImportNode>().map(|h| h.index()), Some(3));
    assert_eq!(ao.downcast::<ModuleNode>(), None, "never the wrong arena");
    assert!(ai.is::<ModuleNode>());
    assert!(!ai.is::<ImportNode>());
    assert_ne!(ai, ao, "same idx, different kind — different addresses");
    // the kind IS the closed enum — a bogus kind is unrepresentable
    // (the compiler refuses it; there is no "unknown" to fall into)
    assert_eq!(ai.kind, NodeKindId::Module);
    assert_eq!(ao.kind, NodeKindId::Import);
    assert_eq!(ai.kind_name(), "Module");
    assert_eq!(ao.kind_name(), "Import");
}
