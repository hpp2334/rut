//! `RustProvider` / `RustProviderBuilder` / `RustRow`: typed in-process host
//! rows deriving their shared `RowSpec` shapes, hashes and descriptor bytes.

use rut_abi::packet::TrapKind;
use rut_abi::provider::{encode_descriptor, row_hash as spec_row_hash, DescriptorRow, RowSpec};
use rut_abi::shape::{Node, Shape, TY_U32};

use crate::{HostArgs, HostRet, HostShape, HostValue, PolicyError, Trap};

use super::future::RustFuture;
use super::{confine, panic_trap};

/// One built Rust host row: its shared locator/shape identity plus its typed
/// handler (or async handler factory).
pub struct RustRow {
    module_path: String,
    leaf: String,
    type_params: u32,
    params: Vec<Shape>,
    ret: Shape,
    row_hash: u64,
    kind: RustRowKind,
}

type SyncHandler = Box<dyn Fn(Vec<HostValue>) -> Result<HostValue, Trap> + Send + Sync>;
type AsyncHandler = Box<dyn Fn(Vec<HostValue>) -> Result<Box<dyn RustFuture>, Trap> + Send + Sync>;

enum RustRowKind {
    Sync(SyncHandler),
    Async(AsyncHandler),
}

impl RustRow {
    /// The module file path under `src/` (`index.rut`, `net/index.rut`, ...).
    pub fn module_path(&self) -> &str {
        &self.module_path
    }

    /// The declared row leaf name.
    pub fn leaf(&self) -> &str {
        &self.leaf
    }

    /// The number of leading generic type-id parameters.
    pub fn type_params(&self) -> u32 {
        self.type_params
    }

    /// Parameter shapes in wire order (including leading type-id leaves).
    pub fn params(&self) -> &[Shape] {
        &self.params
    }

    /// The answer-only inner return shape (never `Shape::future`).
    pub fn ret(&self) -> Shape {
        self.ret
    }

    /// The shared `rut-abi` row hash.
    pub fn row_hash(&self) -> u64 {
        self.row_hash
    }

    /// True for `host async function` rows.
    pub fn is_async(&self) -> bool {
        matches!(self.kind, RustRowKind::Async(_))
    }

    /// Invoke this sync row on decoded host argument values. Panic confinement
    /// maps a handler panic to `Err(Trap { kind: Panic, .. })`.
    pub fn call(&self, args: Vec<HostValue>) -> Result<HostValue, Trap> {
        match &self.kind {
            RustRowKind::Sync(handler) => match confine(|| handler(args)) {
                Ok(result) => result,
                Err(detail) => Err(panic_trap("rust provider sync handler", detail)),
            },
            RustRowKind::Async(_) => Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "rust row {}/{} is async, not sync",
                    self.module_path, self.leaf
                ),
            )),
        }
    }

    /// Start this async row on decoded host argument values. Panic confinement
    /// maps a panic while constructing the future to
    /// `Err(Trap { kind: Panic, .. })`.
    pub fn start(&self, args: Vec<HostValue>) -> Result<Box<dyn RustFuture>, Trap> {
        match &self.kind {
            RustRowKind::Async(handler) => match confine(|| handler(args)) {
                Ok(result) => result,
                Err(detail) => Err(panic_trap("rust provider async handler", detail)),
            },
            RustRowKind::Sync(_) => Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "rust row {}/{} is sync, not async",
                    self.module_path, self.leaf
                ),
            )),
        }
    }
}

/// One package's complete in-process Rust host provider.
pub struct RustProvider {
    package_name: String,
    rows: Vec<RustRow>,
    descriptor: Vec<u8>,
}

impl RustProvider {
    /// Begin building the Rust provider for `package_name`.
    #[allow(clippy::new_ret_no_self)] // contract entry: RustProvider::new answers the builder
    pub fn new(package_name: impl Into<String>) -> RustProviderBuilder {
        RustProviderBuilder {
            package_name: package_name.into(),
            rows: Vec::new(),
        }
    }

    /// The package name these rows bind to.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// The provider's rows in declaration order.
    pub fn rows(&self) -> &[RustRow] {
        &self.rows
    }

    /// The shared ABI-v1 descriptor payload for these rows.
    pub fn descriptor(&self) -> &[u8] {
        &self.descriptor
    }
}

/// Typed builder for one package's [`RustProvider`] rows.
pub struct RustProviderBuilder {
    package_name: String,
    rows: Vec<RustRow>,
}

impl RustProviderBuilder {
    /// Add a typed sync row. `A` is the handler argument tuple/list (each
    /// element is one wire parameter), `R` is the single crossing answer.
    pub fn sync_row<A, R, F>(mut self, module_path: &str, leaf: &str, f: F) -> RustProviderBuilder
    where
        A: HostArgs + HostShape + 'static,
        R: HostRet + HostShape + 'static,
        F: Fn(A) -> Result<R, Trap> + Send + Sync + 'static,
    {
        let row = sync_row_of(&self.package_name, module_path, leaf, 0, f);
        self.rows.push(row);
        self
    }

    /// Add a typed sync generic row. `A` includes the leading `u32` type-id
    /// arguments; `type_params` records their count.
    pub fn sync_generic<A, R, F>(
        mut self,
        module_path: &str,
        leaf: &str,
        type_params: u32,
        f: F,
    ) -> RustProviderBuilder
    where
        A: HostArgs + HostShape + 'static,
        R: HostRet + HostShape + 'static,
        F: Fn(A) -> Result<R, Trap> + Send + Sync + 'static,
    {
        let row = sync_row_of(&self.package_name, module_path, leaf, type_params, f);
        self.rows.push(row);
        self
    }

    /// Add a typed async row whose handler constructs one [`RustFuture`].
    pub fn async_row<A, R, F>(mut self, module_path: &str, leaf: &str, f: F) -> RustProviderBuilder
    where
        A: HostArgs + HostShape + 'static,
        R: HostRet + HostShape + 'static,
        F: Fn(A) -> Box<dyn RustFuture> + Send + Sync + 'static,
    {
        let row = async_row_of::<A, R, F>(&self.package_name, module_path, leaf, 0, f);
        self.rows.push(row);
        self
    }

    /// Add a typed async generic row. `A` includes the leading `u32` type-id
    /// arguments; `type_params` records their count.
    pub fn async_generic<A, R, F>(
        mut self,
        module_path: &str,
        leaf: &str,
        type_params: u32,
        f: F,
    ) -> RustProviderBuilder
    where
        A: HostArgs + HostShape + 'static,
        R: HostRet + HostShape + 'static,
        F: Fn(A) -> Box<dyn RustFuture> + Send + Sync + 'static,
    {
        let row = async_row_of::<A, R, F>(&self.package_name, module_path, leaf, type_params, f);
        self.rows.push(row);
        self
    }

    /// Validate every closure row, reject duplicate `(module_path, leaf)`
    /// locators, compute row hashes and encode the shared descriptor.
    pub fn build(self) -> Result<RustProvider, PolicyError> {
        let RustProviderBuilder { package_name, rows } = self;
        if package_name.is_empty() {
            return Err(PolicyError("rust provider package name is empty".into()));
        }
        for (i, row) in rows.iter().enumerate() {
            validate_row(row)?;
            for prev in &rows[..i] {
                if prev.module_path == row.module_path && prev.leaf == row.leaf {
                    return Err(PolicyError(format!(
                        "duplicate rust provider row {}/{}",
                        row.module_path, row.leaf
                    )));
                }
            }
        }
        let descriptor = build_descriptor(&package_name, &rows)?;
        Ok(RustProvider {
            package_name,
            rows,
            descriptor,
        })
    }
}

fn row_hash_of(
    package_name: &str,
    module_path: &str,
    leaf: &str,
    type_params: u32,
    params: &[Shape],
    ret: Shape,
    is_async: bool,
) -> u64 {
    spec_row_hash(&RowSpec {
        package_name,
        module_path,
        leaf,
        type_params,
        params,
        ret,
        is_async,
    })
}

fn sync_row_of<A, R, F>(
    package_name: &str,
    module_path: &str,
    leaf: &str,
    type_params: u32,
    f: F,
) -> RustRow
where
    A: HostArgs + HostShape + 'static,
    R: HostRet + HostShape + 'static,
    F: Fn(A) -> Result<R, Trap> + Send + Sync + 'static,
{
    let params = A::host_param_shapes();
    let ret = R::host_shape();
    let row_hash = row_hash_of(
        package_name,
        module_path,
        leaf,
        type_params,
        &params,
        ret,
        false,
    );
    let handler: SyncHandler = Box::new(move |args| {
        let a = A::from_host_values(args)?;
        let r = f(a)?;
        r.into_host_value()
    });
    RustRow {
        module_path: module_path.to_owned(),
        leaf: leaf.to_owned(),
        type_params,
        params,
        ret,
        row_hash,
        kind: RustRowKind::Sync(handler),
    }
}

fn async_row_of<A, R, F>(
    package_name: &str,
    module_path: &str,
    leaf: &str,
    type_params: u32,
    f: F,
) -> RustRow
where
    A: HostArgs + HostShape + 'static,
    R: HostRet + HostShape + 'static,
    F: Fn(A) -> Box<dyn RustFuture> + Send + Sync + 'static,
{
    let params = A::host_param_shapes();
    let ret = R::host_shape();
    let row_hash = row_hash_of(
        package_name,
        module_path,
        leaf,
        type_params,
        &params,
        ret,
        true,
    );
    let handler: AsyncHandler = Box::new(move |args| {
        let a = A::from_host_values(args)?;
        Ok(f(a))
    });
    RustRow {
        module_path: module_path.to_owned(),
        leaf: leaf.to_owned(),
        type_params,
        params,
        ret,
        row_hash,
        kind: RustRowKind::Async(handler),
    }
}

fn validate_row(row: &RustRow) -> Result<(), PolicyError> {
    if row.module_path.is_empty()
        || row.module_path.starts_with('/')
        || row.module_path.contains('\\')
        || row
            .module_path
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return Err(PolicyError(format!(
            "rust provider row `{}/{}`: module_path must be a relative file path under src/",
            row.module_path, row.leaf
        )));
    }
    if row.leaf.is_empty() || row.leaf.chars().any(|c| c.is_whitespace() || c == '/') {
        return Err(PolicyError(format!(
            "rust provider row `{}/{}`: leaf must be a non-empty row name",
            row.module_path, row.leaf
        )));
    }
    if row.type_params > 0 {
        let count = row.type_params as usize;
        let type_id_shape = Shape::elem(TY_U32);
        if row.params.len() < count
            || row.params[..count]
                .iter()
                .any(|shape| *shape != type_id_shape)
        {
            return Err(PolicyError(format!(
                "rust provider row `{}/{}`: type_params {count} requires that many leading \
                 TY_U32 type-id parameter shapes",
                row.module_path, row.leaf
            )));
        }
    }
    if row.ret.is_future() {
        return Err(PolicyError(format!(
            "rust provider row `{}/{}`: return shape must be the inner answer, never Future",
            row.module_path, row.leaf
        )));
    }
    if row.is_async() && row.ret.nodes().iter().any(|n| matches!(n, Node::Tuple(_))) {
        return Err(PolicyError(format!(
            "rust provider async row `{}/{}`: answer shape must be one crossing shape, never a tuple",
            row.module_path, row.leaf
        )));
    }
    Ok(())
}

fn descriptor_size_err() -> PolicyError {
    PolicyError("rust provider descriptor size overflow".into())
}

fn build_descriptor(package_name: &str, rows: &[RustRow]) -> Result<Vec<u8>, PolicyError> {
    let mut needed = 12usize
        .checked_add(package_name.len())
        .ok_or_else(descriptor_size_err)?;
    for row in rows {
        let mut row_bytes = 25usize;
        for shape in &row.params {
            let (_buf, n) = shape.to_bytes();
            if n == 0 {
                return Err(PolicyError(format!(
                    "rust provider row `{}/{}` has an invalid parameter shape",
                    row.module_path, row.leaf
                )));
            }
            row_bytes = row_bytes.checked_add(n).ok_or_else(descriptor_size_err)?;
        }
        let (_rbuf, rn) = row.ret.to_bytes();
        if rn == 0 {
            return Err(PolicyError(format!(
                "rust provider row `{}/{}` has an invalid return shape",
                row.module_path, row.leaf
            )));
        }
        row_bytes = row_bytes.checked_add(rn).ok_or_else(descriptor_size_err)?;
        needed = needed
            .checked_add(row_bytes)
            .ok_or_else(descriptor_size_err)?;
    }
    let desc_rows: Vec<DescriptorRow<'_>> = rows
        .iter()
        .map(|row| DescriptorRow {
            row_hash: row.row_hash,
            type_params: row.type_params,
            params: &row.params,
            ret: row.ret,
            is_async: row.is_async(),
        })
        .collect();
    let mut out = vec![0u8; needed];
    let n = encode_descriptor(package_name, &desc_rows, &mut out).ok_or_else(|| {
        PolicyError(format!(
            "rust provider `{package_name}` descriptor could not be encoded"
        ))
    })?;
    out.truncate(n);
    Ok(out)
}
