//! The handle laws — the capsule stays `Send + Sync` and an
//! `AnyHandle` downcasts by kind first, observed through the public
//! `Doc`/`Ast` doors.

use rut_ast::{AnyHandle, Doc, ImportNode, Interner, ModuleNode, NodeKindId, TreeIndex};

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
    let index = TreeIndex::build(ast);
    let module = ast.root();
    let module_any = module.any();
    let import_any = index.node_at(0).expect("the import edge starts at byte 0");
    assert!(import_any.is::<ImportNode>(), "got {:?}", import_any.kind);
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

    // two real kinds from this tree — the module root and the import
    // edge, each the first node of its own arena, so both sit at slot
    // #0: the kind is the only difference the address carries
    let ai = module_any;
    let ao = import_any;
    assert_eq!(ai.idx, ao.idx, "both arenas hand out slot #0 here");
    assert_ne!(ai, ao, "same idx, different kind — different addresses");
}
