//! `ink`'s host half: the native-module functions
//! `ink::create_logger` / `ink::logger_log` (the rows ride `pkgs/ink/rut`'s
//! own module tree as `pub host fn`).
//!
//! The logger's state is an `opaque` handle owning the name string
//! — rut never sees the host's layout. The rows are declared in
//! `pkgs/ink/rut`'s source; a host installs the bodies.
//! Bindings are the MAGIC shape: the `&str` params are
//! zero-copy borrows of the block store, scoped to exactly the call by
//! the handler's HRTB — the old `arg_bytes` stash is gone.

use std::cell::RefCell;
use std::rc::Rc;

use rut_vm::interp::{HostPkg, Vm};
use rut_vm::OpaqueRef;
use rut_vm::Trap;

/// Build `ink`'s host pkg, routing messages to `sink`. The bindings
/// are TYPED: the derived signatures match
/// pkgs/ink/rut's own `pub host fn` rows, and the install checks the
/// contract at boot time.
pub(crate) fn host_pkg<F>(sink: F) -> HostPkg
where
    F: FnMut(&str) + 'static,
{
    let mut pkg = HostPkg::new("ink");
    let sink = Rc::new(RefCell::new(sink));
    let sink2 = sink.clone();
    pkg.register::<_, (&str,), OpaqueRef, _>(
        ("index.rut", "create_logger"),
        |vm: &mut Vm, name: &str| vm.alloc_opaque_str(name.to_string()),
    );
    pkg.register::<_, (OpaqueRef, i32, &str), (), _>(
        ("index.rut", "logger_log"),
        move |_vm: &mut Vm, _logger: OpaqueRef, _level: i32, msg: &str| -> Result<(), Trap> {
            // zero-copy: `msg` borrows the block store for exactly this call
            (sink2.borrow_mut())(msg);
            Ok(())
        },
    );
    pkg.build()
}
