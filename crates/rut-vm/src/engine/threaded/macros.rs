//! The threaded bodies' local macros: the clean-panic backstop and the
//! const-generic scalar specializations. `macro_rules!`-local — declared
//! first so the family modules see them; nothing is exported.

/// Extract an op's fields. The tag→handler mapping makes a mismatch
/// impossible, but this keeps a **runtime check** so a bug is a clean panic
/// rather than UB. The diverging path is a `#[cold] #[inline(never)]` call,
/// so the compiler treats it as rarely taken and keeps it off the hot path
/// while the check itself stays.
macro_rules! unreachable_op {
    ($($t:tt)*) => {{
        #[cold]
        #[inline(never)]
        fn bad_op() -> ! {
            panic!($($t)*)
        }
        bad_op()
    }};
}

macro_rules! int_arith {
    ($name:ident, $variant:ident, $OP:expr, $WRAP:expr) => {
        pub(super) unsafe fn $name(
            &mut self,
            op: &Op,
            regs: *mut Slot,
            pc: u32,
        ) -> Result<Flow<RootRet>, Trap> {
            let Op::$variant { prim, dst, a, b } = op else {
                unreachable_op!(concat!(stringify!($name), ": unexpected op"))
            };
            let x = unsafe { *regs.add(*a as usize) };
            let y = unsafe { *regs.add(*b as usize) };
            let v = self.arith_int::<$OP, $WRAP>(*prim, x, y)?;
            unsafe { *regs.add(*dst as usize) = v };
            Ok(Flow::Next(pc + 1))
        }
    };
}

macro_rules! float_arith {
    ($name:ident, $variant:ident, $FOP:expr) => {
        pub(super) unsafe fn $name(
            &mut self,
            op: &Op,
            regs: *mut Slot,
            pc: u32,
        ) -> Result<Flow<RootRet>, Trap> {
            let Op::$variant { prim, dst, a, b } = op else {
                unreachable_op!(concat!(stringify!($name), ": unexpected op"))
            };
            let x = unsafe { *regs.add(*a as usize) };
            let y = unsafe { *regs.add(*b as usize) };
            let v = self.arith_float::<$FOP>(*prim, x, y);
            unsafe { *regs.add(*dst as usize) = v };
            Ok(Flow::Next(pc + 1))
        }
    };
}

macro_rules! bitop {
    ($name:ident, $variant:ident, $OP:expr) => {
        pub(super) unsafe fn $name(
            &mut self,
            op: &Op,
            regs: *mut Slot,
            pc: u32,
        ) -> Result<Flow<RootRet>, Trap> {
            let Op::$variant { prim, dst, a, b } = op else {
                unreachable_op!(concat!(stringify!($name), ": unexpected op"))
            };
            let x = unsafe { *regs.add(*a as usize) };
            let y = unsafe { *regs.add(*b as usize) };
            let v = self.bitop_int::<$OP>(*prim, x, y)?;
            unsafe { *regs.add(*dst as usize) = v };
            Ok(Flow::Next(pc + 1))
        }
    };
}

macro_rules! cmpi {
    ($name:ident, $variant:ident, $OP:expr) => {
        pub(super) unsafe fn $name(
            &mut self,
            op: &Op,
            regs: *mut Slot,
            pc: u32,
        ) -> Result<Flow<RootRet>, Trap> {
            let Op::$variant { prim, dst, a, b } = op else {
                unreachable_op!(concat!(stringify!($name), ": unexpected op"))
            };
            let x = unsafe { *regs.add(*a as usize) };
            let y = unsafe { *regs.add(*b as usize) };
            let v = self.cmp_int::<$OP>(*prim, x, y);
            unsafe { *regs.add(*dst as usize) = Slot::bool(v) };
            Ok(Flow::Next(pc + 1))
        }
    };
}

macro_rules! cmpf {
    ($name:ident, $variant:ident, $OP:expr) => {
        pub(super) unsafe fn $name(
            &mut self,
            op: &Op,
            regs: *mut Slot,
            pc: u32,
        ) -> Result<Flow<RootRet>, Trap> {
            let Op::$variant { dst, a, b } = op else {
                unreachable_op!(concat!(stringify!($name), ": unexpected op"))
            };
            let x = unsafe { *regs.add(*a as usize) };
            let y = unsafe { *regs.add(*b as usize) };
            let v = self.cmp_float::<$OP>(x, y);
            unsafe { *regs.add(*dst as usize) = Slot::bool(v) };
            Ok(Flow::Next(pc + 1))
        }
    };
}

/// One `impl Machine` delegate per op: the ABI method forwards to the
/// family module's inherent `t_*` body.
macro_rules! threaded_delegate {
    ($op:ident => $body:ident) => {
        #[inline]
        unsafe fn $op(&mut self, op: &Op, regs: *mut Slot, pc: u32) -> Result<Flow<RootRet>, Trap> {
            unsafe { self.$body(op, regs, pc) }
        }
    };
}
