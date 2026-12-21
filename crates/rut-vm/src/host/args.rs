//! The typed host argument bundle: a Rust → rut argument for `Vm::call`
//! (owned values; `&str`/`&[u8]` copy — the embedder's data, an explicit
//! copy is the honest shape). Nameable so embedders can write their own
//! typed dispatch helpers.

use crate::heap::OpaqueRef;
use crate::host::Opaque;
use crate::host::Value;

/// A Rust → rut argument for `Vm::call` (owned values; `&str`/`&[u8]`
/// copy — the embedder's data, an explicit copy is the honest shape).
/// Nameable so embedders can write their own typed dispatch helpers.
pub trait CallArg {
    const NAME: &'static str;
    fn into_value(self) -> Value;
}

macro_rules! call_arg_int {
    ($t:ty, $name:literal) => {
        impl CallArg for $t {
            const NAME: &'static str = $name;
            fn into_value(self) -> Value {
                Value::I64(self as i64)
            }
        }
    };
}

call_arg_int!(i8, "i8");
call_arg_int!(i16, "i16");
call_arg_int!(i32, "i32");
call_arg_int!(i64, "i64");
call_arg_int!(u8, "u8");
call_arg_int!(u16, "u16");
call_arg_int!(u32, "u32");
call_arg_int!(u64, "u64");

impl CallArg for f64 {
    const NAME: &'static str = "f64";
    fn into_value(self) -> Value {
        Value::F64(self)
    }
}

impl CallArg for f32 {
    const NAME: &'static str = "f32";
    fn into_value(self) -> Value {
        Value::F64(self as f64)
    }
}

impl CallArg for bool {
    const NAME: &'static str = "bool";
    fn into_value(self) -> Value {
        Value::Bool(self)
    }
}

impl CallArg for String {
    const NAME: &'static str = "String";
    fn into_value(self) -> Value {
        Value::Str(self)
    }
}

impl CallArg for &str {
    const NAME: &'static str = "&str";
    fn into_value(self) -> Value {
        Value::Str(self.to_string())
    }
}

impl CallArg for Vec<u8> {
    const NAME: &'static str = "Vec<u8>";
    fn into_value(self) -> Value {
        Value::Bytes(self)
    }
}

impl CallArg for &[u8] {
    const NAME: &'static str = "&[u8]";
    fn into_value(self) -> Value {
        Value::Bytes(self.to_vec())
    }
}

impl CallArg for OpaqueRef {
    const NAME: &'static str = "OpaqueRef";
    fn into_value(self) -> Value {
        Value::Opaque(self)
    }
}

impl<T: 'static> CallArg for Opaque<T> {
    const NAME: &'static str = "Opaque";
    fn into_value(self) -> Value {
        Value::Opaque(self.handle().clone())
    }
}

/// A crossing `?T` ARGUMENT (the typed `call`'s mirror of the answer
/// lanes): `None` is `Value::Nil` (the flat nil — `value_in` binds it
/// as the null slot), `Some(v)` re-enters through `v`'s own argument
/// shape and boxes under the declared `?T` row.
impl<T: CallArg> CallArg for Option<T> {
    const NAME: &'static str = "Option";
    fn into_value(self) -> Value {
        match self {
            None => Value::Nil,
            Some(v) => v.into_value(),
        }
    }
}

/// A tuple argument — `Value::Tuple(vec![..])`, bound field by field
/// under the declared record's own field types (`value_in`'s tuple
/// arm).
macro_rules! call_arg_tuple {
    ($($n:ident),+) => {
        impl<$($n: CallArg),+> CallArg for ($($n,)+) {
            const NAME: &'static str = "tuple";
            fn into_value(self) -> Value {
                #[allow(non_snake_case)]
                let ($($n,)+) = self;
                Value::Tuple(vec![$($n.into_value()),+])
            }
        }
    };
}

call_arg_tuple!(A1);
call_arg_tuple!(A1, A2);
call_arg_tuple!(A1, A2, A3);
call_arg_tuple!(A1, A2, A3, A4);
call_arg_tuple!(A1, A2, A3, A4, A5);
call_arg_tuple!(A1, A2, A3, A4, A5, A6);
call_arg_tuple!(A1, A2, A3, A4, A5, A6, A7);
call_arg_tuple!(A1, A2, A3, A4, A5, A6, A7, A8);

/// the argument bundle of a typed `call` — tuples up to arity 8
pub trait CallArgs {
    fn into_values(self) -> Vec<Value>;
}

impl CallArgs for () {
    fn into_values(self) -> Vec<Value> {
        Vec::new()
    }
}

macro_rules! call_args {
    ($($n:ident),+) => {
        impl<$($n: CallArg),+> CallArgs for ($($n,)+) {
            fn into_values(self) -> Vec<Value> {
                #[allow(non_snake_case)]
                let ($($n,)+) = self;
                vec![$($n.into_value()),+]
            }
        }
    };
}

call_args!(A1);
call_args!(A1, A2);
call_args!(A1, A2, A3);
call_args!(A1, A2, A3, A4);
call_args!(A1, A2, A3, A4, A5);
call_args!(A1, A2, A3, A4, A5, A6);
call_args!(A1, A2, A3, A4, A5, A6, A7);
call_args!(A1, A2, A3, A4, A5, A6, A7, A8);
