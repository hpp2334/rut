//! The handle laws — the capsule stays `Send + Sync` and an
//! `AnyHandle` downcasts by kind first, observed through the public
//! `Doc`/`Ast` doors.

use rut_ast::{AnyHandle, Doc, Interner, ModuleNode, NodeKindId, UseNode};

#[test]
fn ast_is_send_sync() {
    // the index is plain data — the capsule stays Send + Sync
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<rut_ast::Ast>();
    assert_send_sync::<AnyHandle>();
}

#[test]
fn any_handle_downcasts_by_kind_first() {
    // real handles from a parsed document: the module root and a `use`
    // item — each address names one kind, and its downcast finds it
    let doc = Doc::parse("use foo::bar;\n".to_string(), &mut Interner::new());
    let ast = doc.ast();
    let module = ast.root();
    let module_any = module.any();
    let use_any = ast.node_at(0).expect("the use item starts at byte 0");
    assert!(use_any.is::<UseNode>(), "got {}", use_any.kind_name());
    let use_h = use_any.downcast::<UseNode>().expect("the kind matches");
    assert_eq!(use_h.any(), use_any);
    assert_eq!(
        use_any.downcast::<ModuleNode>(),
        None,
        "never the wrong arena"
    );

    assert_eq!(module_any.downcast::<ModuleNode>(), Some(module));
    assert_eq!(
        module_any.downcast::<UseNode>(),
        None,
        "never the wrong arena"
    );
    assert!(module_any.is::<ModuleNode>());
    assert!(!module_any.is::<UseNode>());
    assert_eq!(AnyHandle::from(module), module_any);
    assert_eq!(module_any.kind, NodeKindId::Module);
    assert_eq!(use_any.kind, NodeKindId::Use);
    assert_eq!(module_any.kind_name(), "Module");
    assert_eq!(use_any.kind_name(), "Use");

    // two real kinds, same slot index — the kind is the only
    // difference the address carries
    let ai = AnyHandle {
        kind: NodeKindId::Module,
        idx: 3,
    };
    let ao = AnyHandle {
        kind: NodeKindId::Use,
        idx: 3,
    };
    assert_eq!(ai.downcast::<ModuleNode>().map(|h| h.index()), Some(3));
    assert_eq!(ai.downcast::<UseNode>(), None, "never the wrong arena");
    assert_eq!(ao.downcast::<UseNode>().map(|h| h.index()), Some(3));
    assert_eq!(ao.downcast::<ModuleNode>(), None, "never the wrong arena");
    assert!(ai.is::<ModuleNode>());
    assert!(!ai.is::<UseNode>());
    assert_ne!(ai, ao, "same idx, different kind — different addresses");
    // the kind IS the closed enum — a bogus kind is unrepresentable
    // (the compiler refuses it; there is no "unknown" to fall into)
    assert_eq!(ai.kind, NodeKindId::Module);
    assert_eq!(ao.kind, NodeKindId::Use);
    assert_eq!(ai.kind_name(), "Module");
    assert_eq!(ao.kind_name(), "Use");
}
