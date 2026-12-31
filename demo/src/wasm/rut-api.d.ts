/**
 * The rut wasm contract.
 *
 * `demo/public/rut.wasm` (built from `crates/rut-wasm` via wasm-pack)
 * carries the wasm-bindgen `RutEngine` class; its methods answer these
 * shapes. This file is the single source of truth — change both together.
 */

export interface Diag {
  /** file label (empty for a root/span-0 refusal) */
  file: string;
  start: number;
  end: number;
  kind: string;
  message: string;
}

// ---- the AST tree (one TS shape per the printer's kind word, 1:1) ----

export type Span2 = [number, number];
export type VisTag =
  | "export" | "export(pkg)"
  | "public" | "public(pkg)"
  | "private";
/** the `linkage` field — the wire emits the word only when the decl
 * spells a non-plain linkage (plain prints nothing) */
export type LinkageTag = "host" | "intrinsic";
export type BinOpTag =
  | "Add" | "Sub" | "Mul" | "Div" | "Mod"
  | "Eq" | "Ne" | "Lt" | "Gt" | "Le" | "Ge"
  | "And" | "Or"
  | "BitAnd" | "BitOr" | "BitXor" | "Shl" | "Shr";
export type UnOpTag = "Neg" | "Not";

// concrete companions (mirrors of the printer's companion types)
export interface AstSeg { name: string; span: Span2; generics?: AstNode[] }
export interface AstMember { ident: string }
/** one record literal's entry (`key: value`, or a bare shorthand key) */
export interface AstRecordField {
  ident: string;
  span: Span2;
  key: AstNode;
  field?: string;
  colon: boolean;
  node: AstNode;
}
export interface AstBound { ident: string; ty: AstNode }
/** f-string part: an interpolation reference node, or a literal chunk */
export type AstFPart = AstNode | { kind: "FStrLit"; str: string };

interface Base { id: number; span: Span2 }

// ---- items ----
export interface AstModule extends Base { kind: "Module"; items: AstNode[] }
export interface AstImport extends Base { kind: "Import"; vis: VisTag; names: string[]; spec: string }
export interface AstAlias extends Base { kind: "Alias"; vis: VisTag; name: string; target: AstNode }
export interface AstModuleConst extends Base { kind: "ModuleConst"; vis: VisTag; name: string; ty?: AstNode; init: AstNode }
export interface AstEnum extends Base { kind: "Enum"; vis: VisTag; name: string; body: Span2; members: AstMember[] }
export interface AstStruct extends Base { kind: "Struct"; vis: VisTag; name: string; body: Span2; generics?: string[]; fields: AstNode[]; methods: AstNode[]; linkage?: LinkageTag; bounds?: AstBound[]; impls?: AstNode[] }
export interface AstInterface extends Base { kind: "Interface"; vis: VisTag; name: string; body: Span2; generics?: string[]; methods: AstNode[] }
export interface AstFn extends Base { kind: "Fn"; vis: VisTag; linkage?: LinkageTag; async?: true; name: string; generics?: string[]; params: AstNode[]; ret?: AstNode; bounds?: AstBound[]; body?: AstNode }
export interface AstPrimitive extends Base { kind: "Primitive"; name: string; body: Span2; generics?: string[]; members: AstNode[] }
export interface AstError extends Base { kind: "Error"; diag?: string } // one diag per message; JSON.parse keeps the last

// ---- members & statements ----
export interface AstFieldDecl extends Base { kind: "FieldDecl"; vis?: VisTag; static?: true; const?: true; name: string; ty: AstNode; init?: AstNode }
export interface AstMethodDecl extends Base { kind: "MethodDecl"; vis?: VisTag; async?: true; marker?: string; name: string; generics?: string[]; params: AstNode[]; ret?: AstNode; bounds?: AstBound[]; body?: AstNode }
export interface AstParam extends Base { kind: "Param"; name: string; ty?: AstNode }
export interface AstSelfParam extends Base { kind: "SelfParam" }
export interface AstBlock extends Base { kind: "Block"; stmts: AstNode[]; tail?: AstNode }
export interface AstLetStmt extends Base { kind: "LetStmt"; const?: true; name: string; destructure?: string; ty?: AstNode; init: AstNode }
export interface AstIf extends Base { kind: "If"; cond: AstNode; then: AstNode; els?: AstNode }
export interface AstWhile extends Base { kind: "While"; cond: AstNode; body: AstNode }
export interface AstForOf extends Base { kind: "ForOf"; const?: true; var: string; destructure?: string; iter: AstNode; body: AstNode }
export interface AstForC extends Base { kind: "ForC"; var: string; init: AstNode; cond: AstNode; update: AstNode; body: AstNode }
export interface AstReturn extends Base { kind: "Return"; value?: AstNode }
export interface AstBreak extends Base { kind: "Break" }
export interface AstContinue extends Base { kind: "Continue" }
export interface AstWhenStmt extends Base { kind: "WhenStmt"; scrut: AstNode; arms: AstNode[] }
export interface AstExprStmt extends Base { kind: "ExprStmt"; expr: AstNode }

// ---- arms & patterns ----
export interface AstWhenArm extends Base { kind: "WhenArm"; pats: AstNode[]; body: AstNode }
export interface AstPatLit extends Base { kind: "PatLit"; expr: AstNode }
export interface AstPatPath extends Base { kind: "PatPath"; segs: AstSeg[] }
export interface AstPatWild extends Base { kind: "PatWild" }
export interface AstPatElse extends Base { kind: "PatElse" }

// ---- types ----
export interface AstTyPath extends Base { kind: "TyPath"; segs: AstSeg[] }
export interface AstTyFn extends Base { kind: "TyFn"; params: AstNode[]; ret: AstNode }
export interface AstTyOpt extends Base { kind: "TyOpt"; inner: AstNode }
export interface AstTyArray extends Base { kind: "TyArray"; elem: AstNode }
export interface AstTyTuple extends Base { kind: "TyTuple"; elems: AstNode[] }
export interface AstTyUnion extends Base { kind: "TyUnion"; elems: AstNode[] }

// ---- expressions ----
export interface AstLit extends Base { kind: "Lit" } // value derived: src.slice(span)
export interface AstAsyncBlock extends Base { kind: "AsyncBlock"; body: AstNode }
export interface AstPath extends Base { kind: "Path"; segs: AstSeg[] }
export interface AstCall extends Base { kind: "Call"; callee: AstNode; args: AstNode[] }
export interface AstMethodCall extends Base { kind: "Method"; recv: AstNode; name: string; generics?: AstNode[]; args: AstNode[] }
export interface AstFieldExpr extends Base { kind: "Field"; recv: AstNode; name: string }
export interface AstIndex extends Base { kind: "Index"; recv: AstNode; idx: AstNode }
export interface AstUnary extends Base { kind: "Unary"; op: UnOpTag; expr: AstNode }
export interface AstBinary extends Base { kind: "Binary"; op: BinOpTag; lhs: AstNode; rhs: AstNode }
export interface AstAssign extends Base { kind: "Assign"; op?: BinOpTag; target: AstNode; value: AstNode }
export interface AstLambda extends Base { kind: "Lambda"; params: AstNode[]; ret?: AstNode; body: AstNode }
export interface AstFStr extends Base { kind: "FStr"; parts: AstFPart[] }
export interface AstRecord extends Base { kind: "Record"; ty: AstNode; fields: AstRecordField[] }
export interface AstTuple extends Base { kind: "Tuple"; elems: AstNode[] }
export interface AstArrayLit extends Base { kind: "ArrayLit"; elems: AstNode[] }
export interface AstArrayRepeat extends Base { kind: "ArrayRepeat"; value: AstNode; count: AstNode }
export interface AstWhenExpr extends Base { kind: "WhenExpr"; scrut: AstNode; arms: AstNode[] }
export interface AstAwait extends Base { kind: "Await"; expr: AstNode }
export interface AstIs extends Base { kind: "Is"; expr: AstNode; ty: AstNode }
export interface AstCast extends Base { kind: "Cast"; expr: AstNode; ty: AstNode }

export type AstNode =
  | AstModule | AstImport | AstAlias | AstModuleConst | AstEnum
  | AstStruct | AstInterface | AstFn | AstPrimitive
  | AstError
  | AstFieldDecl | AstMethodDecl | AstParam | AstSelfParam | AstBlock
  | AstLetStmt | AstIf | AstWhile | AstForOf | AstForC | AstReturn | AstBreak
  | AstContinue | AstWhenStmt | AstExprStmt
  | AstWhenArm | AstPatLit | AstPatPath | AstPatWild | AstPatElse
  | AstTyPath | AstTyFn | AstTyOpt | AstTyArray | AstTyTuple | AstTyUnion
  | AstLit | AstAsyncBlock | AstPath | AstCall | AstMethodCall | AstFieldExpr
  | AstIndex | AstUnary | AstBinary | AstAssign | AstLambda | AstFStr
  | AstRecord | AstTuple | AstArrayLit | AstArrayRepeat | AstWhenExpr
  | AstAwait | AstIs | AstCast;

export interface CompileResult {
  diags: Diag[];
  /** structured AST tree; always present, null for multi-module/refused roots */
  ast: AstNode | null;
  /** structured wasm/text summary (functions/imports/exports/offers/demands) */
  dump: string;
  /** true when compile + provider validation succeeded and `main` exists */
  runnable: boolean;
  /** provider/capability/boot/root refusal message, else null */
  error: string | null;
}

export interface Budget {
  /** checkpoint units the run may execute; 0 = uncapped */
  fuel: number;
  /** bytes the runtime heap may grow; 0 = uncapped */
  heapBytes: number;
}

export interface RunResult {
  /** cumulative lines captured since `run` start (run + resume) */
  lines: string[];
  /** "OutOfFuel" | "OutOfMemory" | trap kind | "NotRunnable", else null */
  trap: string | null;
  /** a RETURNED (?T, err) non-empty error string, distinct from trap */
  err: string | null;
  /** cumulative uint64 decimal string */
  fuelUsed: string;
  /** current live runtime heap bytes, uint64 decimal string */
  heapBytes: string;
  /** true when timer/host work remains for `resume()` */
  pending: boolean;
  /** absolute Date.now() epoch ms uint64 decimal string, else null */
  nextDeadline: string | null;
}

export interface MountResult {
  ok: boolean;
  package: string | null;
  spec: string | null;
  error: string | null;
}

export interface CapabilityResult {
  ok: boolean;
  error: string | null;
}

export interface AbandonResult {
  ok: boolean;
  trap: string | null;
}

export interface RutApi {
  compile(src: string): CompileResult;
  compileManifest(src: string, manifest: string): CompileResult;
  /** mount a source zip (source + manifest + declared provider artifacts) */
  mountPackage(zip: Uint8Array): MountResult;
  /** replace the browser capability grant set (idle-only; invalidates compile) */
  setCapabilities(grantsJson: string): CapabilityResult;
  /** store the wake callback invoked when async host work completes */
  setWake(callback: (() => void) | null): void;
  /** boot the last compiled program with fresh budgets (0 = uncapped) */
  run(budget: Budget): RunResult;
  /** drive one pending host/timer leg (never adds fuel) */
  resume(): RunResult;
  /** gracefully cancel any pending session and discard it */
  abandon(): AbandonResult;
}
