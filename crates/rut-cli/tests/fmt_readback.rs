use rut_cli::logic::fmt::readback;

/// law 5 at the door: a printer output that does not parse clean
/// is refused — the caller exits non-zero before any write, so the
/// file stays untouched. The bad shape is the plan's own founding
/// bug: the bare struct-literal field access the paren lane must
/// never emit again.
#[test]
fn the_write_door_refuses_what_does_not_read_back() {
    assert_eq!(
        readback("function f() {\n    let x = P { a: 1 }.a;\n}\n"),
        Err("the formatted text does not parse clean")
    );
    assert_eq!(readback("function f() {}\n"), Ok(()));
}
