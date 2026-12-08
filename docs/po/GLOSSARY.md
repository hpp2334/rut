# zh-CN 术语表（GLOSSARY）— the binding zh-CN terminology contract

Every translator — human or agent — translating `docs/po/zh_CN.po`
**must follow this glossary**. English (`docs/src/` + `docs/book.toml`)
is the single source of truth: prose changes happen there first, and
the matching `po/zh_CN.po` entries are updated in the same change.
When a new domain term appears in the source, extend this glossary in
the same change that introduces its translation — do not improvise a
private rendering.

Until an entry is translated, the book falls back to the English
source text by design; a partially translated book is a valid book.

## Canonical renderings

| English | zh-CN | Notes |
| --- | --- | --- |
| value | 值 | "everything is a value" → 一切皆值 |
| cell | 单元 | a heap cell → 堆单元；refcounted cell → 引用计数单元 |
| handle | 句柄 | the handle copies, not the cell → 复制的是句柄，不是单元 |
| sharing | 共享 | "sharing is the law/default" → 共享是默认法则 |
| erasure box | 擦除盒 | `opaque` stays code: 擦除盒（`opaque`） |
| downcast | 向下转型 | prose only; `opaque::downcast<T>` stays code |
| fuel | 燃料 | out of fuel → 燃料耗尽 |
| budget | 预算 | heap budget → 堆预算 |
| heap | 堆 | the Rc heap → Rc 堆；the VM heap → VM 堆 |
| host | 宿主 | host application → 宿主应用；host fn → 宿主函数 |
| embedder | 嵌入方 | embedding → 嵌入 |
| boundary | 边界 | host boundary → 宿主边界；value boundary → 值边界 |
| trait | trait | 保留不译（Rust 中文社区惯例；勿译作"特征/特质"） |
| impl block (RETIRED) | impl 块（已废止） | the old `impl I for T` block is retired — historical mentions only; the live form is the head's impl clause (下一行) |
| impl clause | impl 子句 | the head's `impl I1, I2` list (`class C impl I`) — the declaration of conformance; members stay in the type body，子句只命名契约 |
| declared-fill law | 声明填充法则 | fill ≡ declaration → 填充即声明；every declared `(type × interface)` pair fills its row → 每对已声明的 `(type × interface)` 填自己的行；a declared pair whose row is unfilled → 行未填满的已声明配对；boxing site → 装箱位（历史语境——填表已由声明驱动） |
| type body | 类型主体 | a `struct` body: fields first, then methods（the one shape grammar——字段列表只有大括号一种拼法） |
| body method | 主体方法 | a method declared in its type's body — the one member home；markers and `pub` ride it there, and the head's impl clause names the contracts it proves |
| member home | 成员之家 | the type body is a type's one member home → 类型主体是类型唯一的成员之家；no second member home → 没有第二个成员之家 |
| dispatch | 分派 | dynamic dispatch → 动态分派；method dispatch → 方法分派 |
| launched future | 已启动的 future | launch → 启动（launch_future stays code） |
| race | 竞速 | select2 / select_all stay code; race 的动词与名词均译作竞速；loser → 落败者 |
| future | future | 保留不译（概念/类型名；勿译作"未来"） |
| cancellation | 取消 | cancellation flag → 取消标志；checkpoint → 检查点 |
| channel | 通道 | workers and channels → worker 与通道 |
| worker | worker | 保留不译（rut 的独立 VM 隔离单元，非泛指线程） |
| module | 模块 | |
| package | 包 | a source package（源码包）：`rut.jsonc` + `src/`；distinct from a source zip（源码压缩包）——zip 是它打包后的传输形态 |
| manifest | 清单 | the manifest → 清单（`rut.jsonc` stays code） |
| JSONC | JSONC | 保留不译（格式名）；JSONC 切换 → the JSONC cutover；尾随逗号 → trailing commas；`//` 行注释 / `/* */` 块注释 stays code |
| bundle | 捆绑包 | the API's program value — `Session::builder().bundle(program)` mounts the whole world as one value（`bundle` 是代码，程序值不是工件）；the compiled `.rutbundle` artifact is retired — 源码压缩包是唯一的包工件（对照 source zip） |
| runnable unit | 可运行单元 | the manifest makes the directory THE runnable unit — `rut run` accepts a directory or a source zip only; a loose `.rut` file is not a program |
| declaration file | 声明文件 | `.d.rut` stays code |
| bytecode | 字节码 | typed bytecode → 类型化字节码 |
| VM | VM | 保留不译；"virtual machine" spelled out → 虚拟机 |
| trap | 陷阱 | runtime failure mode → 陷阱（trap）；首次出现标注英文。`Trap`（kind 名）与代码中的 trap 保留原文 |
| diagnostics | 诊断 | as prose often 诊断信息 |
| reflection | 反射 | never used for "reified" — see below |
| reified type | 具体化类型 | 首次出现标注英文（reified type）；与"反射"严格区分 |
| borrow | 借用 | |
| nullable | 可空 | nullable box → 可空盒；`?T` stays code |
| closure | 闭包 | |
| generic | 泛型 | |
| struct | 结构体 | `struct` keyword in code stays |
| enum | 枚举 | `enum` keyword in code stays |
| class (RETIRED) | 类（已废止） | the one-record law retired the `class` spelling — `class` is an ordinary identifier; historical mentions only |
| newtype (RETIRED) | 新类型（已废止） | the one-construction law retired the positional decl — every wrapper is an ordinary one-field struct; construction is a struct method (`JsonI64::new(..)`) or a record literal, no call form exists; historical mentions only |
| wrapper | 包装器 | the wrapper family → 包装器家族；wrapped type → 被包装的类型 |
| satisfaction | 满足 | bound matching only（`T requires i32 | str` 语境）；interface conformance 一律译作 implements/implemented → 实现（勿用满足） |
| interface-typed | 接口类型 | interface-typed value → 接口类型的值；interface-typed parameter → 接口类型参数（`x: Shape` 这样的参数位置） |
| destructor | 析构器 | drop → 保留 drop（drop path → drop 路径） |
| weak reference | 弱引用 | |
| cycle | 循环引用 | the cycle collector → 循环收集器 |
| string view | 字符串视图 | slicing → 切片 |
| bytes window | 字节窗口 | `b.slice(from, to)` beside the `str` view → `str` 视图旁的字节窗口；octet bounds → 八位组边界；octet-exact → 按八位组精确；reads go through the window → 读取穿过窗口 |
| materialize | 物化 | concatenation materializes → 拼接即物化；the materializing copy/op → 物化复制/物化操作；fresh owned join → 全新的拥有型拼接 |
| literal level | 字面量级别 | the `#` count after `r`/`f` → `r`/`f` 之后的 `#` 个数；level 0 → 级别 0；multi-line literal → 多行字面量；`r#"..."#` / `f#"..."#` stay code |
| standard library | 标准库 | |
| playground | Playground | 专有名词，不译 |
| compile | 编译 | the compiler → 编译器；frontend → 前端 |
| symbolication | 符号化 | |
| embed loop | 嵌入循环 | |
| compiled group (RETIRED) | 编译组（已废止） | the compiled wire retired with the artifact — 编译组不再存在，仅历史语境 |
| source group (RETIRED) | 源码组（已废止） | the compiled wire's counterpart term retired with it；a host pkg rides its declaration file set — 仅历史语境 |
| riding (generic-source, RETIRED) | 承载（泛型源码承载，已废止） | generic-source riding is retired — historical mentions in source comments only（仅历史语境）；the riding law → 承载法则（仅历史语境，勿在用户可见文本使用）；rides beside the binary → 在二进制旁承载 |
| delivery law (v22, RETIRED) | 交付法则（v22，已废止） | the branded law name is retired from user-facing prose — sweep it（用户可见文本一律改用规范名）：the concept is now instantiation independence（实例化独立）+ templates（模板） |
| instantiation independence | 实例化独立 | the separate-compilation contract → 分离编译契约；the same substitution ⇒ the same body, one row program-wide → 同一替换必得同一代码体，全程序一行；consumer spelling picks shapes, never changes bodies → 消费方拼写挑选形状，绝不改变代码体；no standard word — describe, don't brand → 无标准词——描述而不造词 |
| deterministic reference mode | 确定性参考模式 | whole-program compilation → 全程序编译；the contract, not a fallback → 是契约，不是退路；byte-identical everywhere → 任何机器、任何日期都字节一致 |
| archive | 归档 | the source zip is THE archive now — `rut pack <dir>` writes one deterministic `.zip`（uber-jar / Go `.a` semantics → uber-jar / Go `.a` 语义）；the one publication unit → 唯一的发布单元；shade the closure → 收纳闭包；the retired `.rutbundle` archive → 已退役的 `.rutbundle` 归档（仅历史语境） |
| source zip | 源码压缩包 | the `.zip` source transport（stays code 的部分：`.zip`、`rut.jsonc`、`src/`、`deps/<name>@<fp16>/`）；a package directory packed for travel → 为旅行打包的包目录；compiles with the consumer's toolchain → 用消费方的工具链编译；no compiled artifact to go stale → 没有会过时的编译工件；the publication lane → 发布车道 |
| source transport | 源码传输 | the ONE url-dep kind — the `.zip`：url 的扩展名即种类，non-`.zip` urls refuse at parse（非 `.zip` 的 url 在解析处拒绝）；zips are closed → 压缩包是封闭的（`rut install` 绝不走进去，锁只保留直接行）；compiled wire (RETIRED) → 编译线（已废止）——随编译工件一同退役，仅历史语境 |
| tree flavor | 树风味 | the content identity's ONE input set：被改写的清单 + `src/**.rut` 源码；same source ⇒ same identity → 同一源码即同一标识；wire flavor (RETIRED) → 线风味（已废止）——随编译线退役，仅历史语境 |
| object file (RETIRED) | 目标文件（已废止） | there is no object file and no `mod.rutc` — the compiled object retired with the wire，仅历史语境 |
| declaration entry (RETIRED) | 声明条目（已废止） | pack no longer generates a declaration entry — `.d.rut` files ride the source zip as source；仅历史语境 |
| linking truth (RETIRED) | 链接的真相（已废止） | no consumer binds exports from a binary — every consumer compiles from source；仅历史语境 |
| editing truth (RETIRED) | 编辑的真相（已废止） | the declaration entry retired with it；仅历史语境 |
| surface validation at compile | 编译期表面校验 | the consumer compile reads the dependency's surface — derived from that dependency's own source in the same run (for a host pkg, its `.d.rut` text) → 消费者编译读取依赖的表面——同一次运行中由依赖自己的源码派生（宿主包则读其 `.d.rut` 文本） |
| load + relocate | 加载 + 重定基 | ids rebase onto the loader's numbering → id 重定基到加载者的编号 |
| compilation session | 编译会话 | impl detail — `Session` stays code; never user-facing → 实现细节，绝不出现在用户侧 |
| pre-instantiated bodies (RETIRED) | 预实例化代码体（已废止） | no pre-instantiation exists — 每个消费方拼写的形状都在同一次整闭包编译中从源码编译；仅历史语境 |
| auto-offered core / prelude | 自动 offer 的 core / prelude | like Go's runtime → 类似 Go 的运行时（`core` 与 `core_host` 自动 offer 给每次编译） |
| host bindings | 宿主绑定 | host pkg / rows（FFI）→ 宿主包及其行 |
| template | 模板 | the string template surface — `f"..."` 字面量编译为模板构造（literal chunks + boxed values），不是预渲染文本；the compiled artifact's template windows are retired while the in-memory binary's template window stays → 编译工件的模板窗口已废止，内存内二进制的模板窗口保留 |
| scope ledger (RETIRED) | 作用域台账（已废止） | `rut.scopes` and pack-time scopes retired with the compiled wire；仅历史语境（逃生路是消费者自己的 `deps` 行） |
| rebase | 重定基 | packed ids rebase onto the loader's numbering |
| symbol stripping | 符号剥离 | the shipped `--strip` lane and `rut-core::strip` retired with the compiled artifact — no strip capability remains；仅历史语境 |
| sidecar (RETIRED) | 旁车（已废止） | the `.rutsym` sidecar retired with the compiled wire — no shipped stripped artifact carries one；仅历史语境 |
| symbol table | 符号表 | the private restore half; not a secret |
| mangled name | 改名后的名称 | the strip's rename — `%N` stays code；动词 mangle → 改名 |
| keep-set | 保留集 | names that never rename（host ABI、exports、pkg specs） |
| temporary-run lane | 临时运行车道 | the CLI's role — quick experiments (run/fmt/dump/pack)，不是交付路径；两条消费车道都叫车道 |
| git dependency | git 依赖 | the Cargo dependency form that ships the engine crates |
| pin | 固定值 | the sha256 pin → sha256 固定值；动词 pin（把依赖固定到某哈希）→ 固定；the pin's source is `rut.lock` — 固定值以 `rut.lock` 为源（the pin = lock law → 固定值即锁法则） |
| rut.lock | `rut.lock` | stays code（同 `rut.jsonc`）；the pin ledger → 固定值清单；one per walk root → 每个遍历根一份；committed → 随清单一起提交；byte-deterministic → 字节确定 |
| rut install | `rut install` | stays code；the lock-writing lane → 写入 `rut.lock` 的车道；`--locked` stays code（CI 校验车道，绝不写入） |
| walk root | 遍历根 | the lock pins the whole closure at the walk root → 锁在遍历根固定整个闭包 |
| fetch | 拉取 | the `DepRemote` contract → `DepRemote` 契约（代码不译）；re-warm → 再预热（the `rut install --locked` lane → `rut install --locked` 车道） |
| bracket marker | 括号标记 | `[disposal]` stays code（v31 起唯一的标记；`[iterable]`/`[constructor]` 已废止）；标记词不译——方括号即指定 |
| marker | 标记 | the closed marker set → 封闭标记集；designation by bracket, not name → 以方括号指定，而非以名字指定 |
| designated surface | 指定表面 | the one designated surface：`[disposal]`（引擎事件）——stay code；the designation routes the call → 指定路由调用；designate → 指定 |
| designated slot | 指定槽位 | the consumer's disposal path reads this slot → 消费方的 disposal 路径读取该指定槽位 |
| snapshot (iteration) | 快照 | the walk is the snapshot taken when the loop starts → 遍历走的是循环开始时拍下的快照；host-side snapshot → 宿主侧快照 |
| sequence (the for-of target) | 序列 | `for..of` takes a sequence only → `for..of` 只接受序列（`[T]`/`map`/`str`/`bytes`）；needs a sequence → 需要一个序列 |
| sealed / open (record) | 封闭 / 开放（记录） | v31 字段可见性法则：一条记录在其每个字段都可见的位置是开放的，否则在那里封闭；the seal → 封印（the seal is field visibility → 封印就是字段可见性）；封闭记录经由结构体方法构造（construct through struct methods） |
| vouching read | 受保读取 | depot 的读取（`entry(name, sha, url)`）：条目的元数据在每次加载时为锁的固定值作保；the pin gate at the mount door → 挂载门上的固定值门 |
| member drive | 成员驱动 | a user type drives its own iteration through its members → 用户类型通过自身成员驱动迭代；drive → 驱动 |
| birth order | 出生顺序 | the never-recycled birth handle IS the order → 永不回收的出生句柄即顺序；insertion order of live entries → 存活条目的插入顺序 |
| mint (verb) | 铸造 | the engine mints the frame → 引擎铸造帧；engine-minted → 引擎铸造 |
| async block | async 块 | `async { .. }` stays code；the async primitive → async 原语 |
| inject | 注入 | the weave injects the resume context → 编织注入恢复上下文；injected, never spelled → 注入，绝不拼写 |
| remote (policy) | 远程（策略） | the remote policy → 远程策略；`DepRemote`/`HttpRemote`/`Loader`/`Loaded` stay code |
| cache-first | 缓存优先 | a hit never touches the network → 命中则绝不触碰网络 |
| offline remote | 离线远程 | `HttpRemote::offline` — cache-only → 只用缓存；prime the cache → 预热缓存 |
| poisoned entry | 被污染的条目 | the eviction law → 驱逐法则；the poisoned store dir → 被污染的存储目录（meta 点名该 url 的目录整体删除，下一次 `install` 重新取回自愈） |
| global dep store | 全局依赖存储 | `$RUT_HOME` 下按内容寻址的依赖存储（`deps/<name>@<sha256[:16]>/`）；store 统一译作存储（git 仓库才是仓库）；fills the store → 填充存储；a store hit → 存储命中；re-warms the store → 再预热存储；no dep cache lands beside a project → 依赖缓存绝不落在项目旁边；the walk's `.rut/unpacked/` scratch → 遍历的 `.rut/unpacked/` 解包草稿（`.zip` 依赖按内容寻址一次性解包、gitignored 机器输出） |
| run cache (RETIRED) | 运行缓存（已废止） | there is no run cache — every run compiles the sources it was given；仅历史语境 |
| the pin IS the address | 固定值即地址 | `<name>@<sha256[:16]>`——清单行的名字 + 锁固定值的前 16 位十六进制；content-addressed → 按内容寻址 |
| verify-then-publish | 先校验后发布 | install/fetch 的发布协议：整个依赖目录（工件 + meta + 解包树）填进 tmp 兄弟目录，一次原子改名落位（verify-then-rename → 先校验后改名）；readers never re-hash → 读取者绝不重新哈希（安装期校验是唯一一次哈希） |
| store-first | 存储优先 | 对照 cache-first → 缓存优先；store root → 存储根目录 |
| per-project install lock | 每项目安装锁 | `rut install` 的内核强制（kernel-enforced）互斥锁，落位 `$RUT_HOME/locks/<sha256(canonical project path)[:16]>.lock`；holder → 持有者（锁文件里记录 pid/启动时间/命令，仅供等待者宣报）；the lock rides the file descriptor → 锁搭载在文件描述符上（崩溃或 Ctrl-C 自动释放，绝无残留锁清理代码）；readers never lock → 读取者绝不加锁；lock-free → 无锁（存储靠按内容寻址保持无锁）；wait → 等待（10 分钟期限，超时点名持有者响亮失败） |
| mount door | 挂载门 | the loader's mount point where the pin is law — 每次加载都校验 |
| rode-along dep | 随行依赖 | a url dep riding a consumer's source zip — embedded under `deps/<name>@<fp16>/`；rides along transitively → 传递随行 |
| nameability | 可命名性 | the declaration-scoped use law → 可命名性按声明划定（nameability is declaration-scoped）：一个包只能 `use` 自己清单点名的头（`deps` ∪ 根上的 `dev-deps` ∪ `core`）；transitive mount ≠ nameable → 传递挂载不等于可命名；D5 stays code |
| content identity | 内容标识 | a dep's dirname: `name@<fp16>` — the first 16 hex chars of sha256 over the package's own rewritten manifest and its `src/**.rut` sources (path-framed, path-sorted)，`name@<fp16>` stays code；同一源码 ⇒ 同一标识，同一标识只挂载一次（精确去重） |
| coexistence | 共存 | 同名两个内容标识并肩挂载；多标识之下裸 `use` 头是响亮的歧义——用自己的 `deps` 行固定其一（作用域台账车道已退役） |
| one-name law | 单一名字法则 | the per-file file-scope name law（modules-and-visibility）——一个文件的作用域里每个名字至多绑定一次（任何种类的声明或 use 叶子）；第二处拼写报错并引用第一处；second spelling → 第二处拼写；the layer model → 分层模型（local → 文件作用域 → ambient，内层优先）；file scope → 文件作用域；ambient → 环境性的（既有译名不变） |
| cursor | 游标 | the JSON cursor → JSON 游标；a cursor speaks JSON grammar → 游标说 JSON 语法 |
| terminal door | 终端门 | the entry owns the one terminal door → 入口拥有唯一的终端门 |
| misuse | 误用 | `Misuse`（kind 名）stays code；prose → 误用 |
| map | `map` | the primitive keyed table stays code（类型名不译）；map literal → `map` 字面量（`map<K, V>{ .. }`）；keyed collection → 键控集合；keyed table → 键控表；index read → 索引读取；compound assignment → 复合赋值；pair iteration → 成对迭代；the key set → 键集合 |
| unit map | 单元映射 | `map<K, nil>` — a set is the unit map → 集合即单元映射（`map<K, nil>`）；keys only, no value column → 只有键，没有值列 |
| a set is `map<K, nil>` | 集合即 `map<K, nil>` | the user-facing set rule —— 没有 `set` 类型、没有集合字面量简写；set literal → 集合字面量 |

First mention of a glossary term in a chapter may carry the English in
parentheses — 中文（English） — when the mapping is not obvious from
context; after that, use the zh-CN rendering alone.

## Hard rules

1. **Code never translates.** Inline code spans, fenced code blocks,
   identifiers, type names, field/method names, keywords, numeric
   literals, and URLs stay byte-identical: `rut`, `opaque`,
   `opaque::downcast<T>`, `entry fn main`, `rut.jsonc`, `.d.rut`,
   `mod.rut`, `mod.d.rut`, `rc`, `spawn`, CLI verbs (`rut run`, `rut build`,
   `rut check`, `rut fmt`, `rut doc`, …), package names (`core`,
   `ink`, `nmapset`, …).
2. **Product and tool names stay unchanged**: mdbook, mdbook-i18n-helpers,
   Cloudflare Pages, Cloudflare Workers, highlight.js, GitHub, Rust,
   Cargo, wasm/WebAssembly.
3. **zh-CN punctuation in prose**: use ，。：；？！ and full-width
   parentheses （）, quotes "" '' — never half-width `, . : ; ? ! ( )`
   in Chinese sentences. Punctuation INSIDE code spans, fenced blocks,
   link targets, and identifiers is exempt (rule 1). The delimiter of a
   full-width parenthetical touching a code span is still full-width:
   擦除盒（`opaque`）.
4. **Markdown and hljs semantics are load-bearing.** Do not add/remove
   or reorder markdown structure: heading levels, list markers, table
   pipes and column counts, link reference definitions, emphasis
   markers, and fenced-block info strings (` ```rut `) must survive
   translation exactly. Highlight spans are baked client-side from the
   fence language — never hand-insert `<span>` classes or HTML into
   translated prose. Link TEXT may be translated; link TARGETS may not.
5. **Fenced code blocks are translated only in their comments** (and
   only when marked translatable); string literals and code text stay
   as-is unless the surrounding prose explicitly presents them as
   illustrative output. When in doubt, leave the block untouched.
6. **Chapter/section titles follow the glossary** and stay short; the
   sidebar, search index, and anchors derive from them. Do not add the
   English in parentheses to titles.
| seeded fetcher | 预置取回器 | RETIRED — the seed shape is gone; the remote policy is named explicitly now（远程策略） |
| builder | 构建器 | `HostPkg` builder → `HostPkg` 构建器（`HostPkg` stays code）；`Vm::builder()` stays code |
| installer lane | 安装者车道 | 对照 the raw lane → 原生车道；宿主函数体经 `hosts.install_host_pkg(&ctx, pkg)` 安装（上下文来自 `program.host_pkg_ctx()`；复用提供走 `Session::builder().host(..)`） |
| rows snapshot | 行快照 | RETIRED as `mount snapshot` — the snapshot now reads off the offered pkgs（`rut_driver::host_pkg_ctx(pkgs)` stays code） |
| first-mount-wins | 先挂载者胜 | |
| inert merge | 惰性合并 | inert extras → 惰性额外物 |
| decl root / compiled root | 声明根 / 编译根 | the v6/v5 pairing → 配对是完全的（the pairing is total） |
| walk | 遍历 | rut-native 的目录遍历（the walk）；the deps walk → deps 遍历；动词 walk → 遍历；对照 offer |
| offer | offer | 保留不译（`.pkg(..)` 的提供法则，名词）；动词 offer(s) → 提供；first-pkg-wins → 先提供者优先；the offer lane → offer 车道 |
| first-pkg-wins | 先提供者优先 | 链上的 first-mount-wins（先挂载者胜） |
| file module | 文件模块 | a `mod NAME;`-declared child: `NAME/mod.rut` beside the declaring file, or the single-file `NAME.rut`（`mod` 为代码） |
| directory form | 目录形式 | the `NAME/mod.rut` child spelling — probed first |
| single-file form | 单文件形式 | the `NAME.rut` child spelling beside the declaring file; mounts at the logical mod path `NAME` exactly as the directory would |
| both spellings | 两种拼法 | both forms present is the loud ambiguity — keep one |
| root module | 根模块 | the package's `src/mod.rut` under its `src/` shell (the manifest stays at the package root) |
| src shell | `src/` 壳 | a package's module tree lives under `src/` beside the manifest: root `src/mod.rut` (host default `src/mod.d.rut`), children beside the declaring file inside the shell; directory grammar only — the source zip keeps the canonical `mod.rut` names |
| module tree | 模块树 | the mounted file-module set of a package |
| qualified position | 限定位置 | the `::`-spelled intra-package reference（`layout::Column` stays code）；dot → 点号（`.` 只拼值访问） |
| use path | use 路径 | the `::`-spelled import path（`use` 为代码） |
| intra-package import | 包内导入 | the own-package use lane — a use head naming the consumer's own package（its name → the root module，a `mod` edge → the walked child）；own package → 本包；own module edge → 本包模块边 |
| path separator | 路径分隔符 | `::` — THE path separator: every name-resolution path spells its segments with it（每条名称解析路径的段都由它拼写）；`.` is value access only |
| value access | 值访问 | fields, instance methods, tuple indices → 字段、实例方法、元组索引（`.` 的唯一职责） |
| mount | 挂载 | mounting is declared, not discovered → 挂载由声明决定，而非目录发现 |
| declarations are the graph | 声明即图 | the `mod` decls ARE the module set — never a directory listing |
| repealed | 已废除 | a retired manifest key refuses loudly → 被废除的键会大声拒绝并给出修复方法 |
| module rows (RETIRED) | 模块行（已废止） | the `rut.mods` envelope section retired with the compiled wire（仅历史语境）——声明行现在由 `mod` 声明与文件模块携带；the in-memory binary's module rows stay → 内存内二进制的模块行保留 |
| riding source | 承载源码 | generic-source riding：the source that serves consumer-spelled shapes |
| run chain | 运行链 | `Session::builder()..compile()` 的组合 —— `Bundle` → `Session` → `Compiled` → `Vm` 一值贯通 |
| auto-ride / auto-offer | 自动承载 / 自动 offer | core 在 `.compile()` 中自动承载（riding → 承载）；除非已 offer 了名为 `core` 的包 |
| yield | 产出 | a walk's yield → 遍历的产出（`Walk { pkgs, root }`） |
| world | 世界 | the walk's world → 遍历的世界；close the world → 收束世界；the consumer's world → 消费者的世界 |
| named record | 具名记录 | user struct/class rows; never cross → 具名记录永不跨越 |
| anonymous tuple | 匿名元组 | the `(T, ..)` spelling crosses field-by-field → 匿名元组逐字段跨越 |
| scaffold | 脚手架 | 动词 scaffold → 搭建脚手架；`rut new` scaffolds a directory → 为目录搭建脚手架 |
| clobber | 覆盖 | refuse to clobber → 拒绝覆盖（已有的文件）；clobber refusal → 拒绝覆盖 |
| basename | 基名 | the target's basename → 目标的基名 |
| derived name | 派生名 | the package name derived from the basename → 从基名派生的包名 |
| every-field-covered law | 字段全覆盖法则 | 字面量必须覆盖每个字段——在字面量里写出，或由该字段的声明初始化器（declared initializer）覆盖；省略无初始化器字段是编译错误（`missing field … (the every-field-covered law)` 诊断原文保留） |
| duplicate field | 重复字段 | `duplicate field … in the … literal` 诊断原文保留；无“后者胜”（last-wins） |
| unknown import | 未知导入 | use 行即拒绝点；`` `X` has no `Y` — unknown import `` 诊断原文保留 |
| re-export | 再导出 | `pub use` 的法则名；re-export edge → 再导出边；the imported names join the module's public surface → 被导入的名字加入模块的公开表面 |
| leaf gate | 叶子门 | the qualified-use leaf gate reads the module's decl rows → use 叶子门读取模块的声明行 |
| tail | 尾表达式 | block tail → 块的尾表达式；紧贴块的 `}`、不带 `;` 的最后一个表达式，即块的值；尾位置（tail position）；无尾表达式 → 无尾/保持无尾；首现标注英文（tail） |
| `;`-decides law | “`;` 说了算”法则 | `;` 收尾的语句丢弃其值，紧贴 `}` 的表达式是块的尾表达式；`let` 始终要求 `;` |
| implicit return | 隐式返回 | fn 体/lambda 块体的尾表达式即隐式返回；definite-return law → 必然返回法则（`missing return: …` 诊断原文保留） |
| `if` atom | `if` 原子 | `if` 的表达式形式（`if` stays code）；parens required → 括号不可省；statement form → 语句形式；expression form → 表达式形式 |
| value block | 值块 | 产生值的块；value-producing arm → 产生值的分支；arm → 分支（`when`/`if` 的分支，`->` 之后的部分） |
| face / shell | 面 / 外壳 | the stdio face → stdio 面；the wasm face → wasm 面；the two shells that serve the core → 服务核心的两个外壳；the core owns no transport → 核心不承担传输 |
| const binding | 常量绑定 | the `const` statement head（`const` stays code）——mutability 的唯一 opt-out（退出选择）：浅层（shallow → 浅层），只拒绝绑定自身的重新赋值（reassign → 重新赋值），透过值的写入（write-through → 穿透写入）照旧；`const`-binding law → 常量绑定法则 |
| module const | 模块常量 | 模块作用域的 `const NAME: T = value;` 声明：加载期字面量（load-time literal）初始化、不可重新赋值、无可变模块状态；`pub const` 是表面拼写；模块作用域的 `let` 是一条诊断（`let` is a function-local binding），从不静默改写 |
| surface const (RETIRED) | 表面常量（已废止） | the host-surface const lane died with `calc_host`——`.d.rut` 拒绝 `pub const`：宿主表面只声明 `pub host fn` 行，常量活在 lib 模块里（普通模块常量）；模块常量经 `pub use` 再导出边落在导出方的表面上（core 的 `pub use codec::{ NAN }` 即此形状）；仅历史语境保留 |
| const field | const 字段 | 结构体字段上的 const 法则——与常量绑定共用同一关键词、同一条浅层法则：`const` 字段在构造之后不可重新赋值（the write gate → 写入门），构造是唯一的写入者（声明初始化器或拼出它的字面量；没有任何方法——结构体自己的方法也不例外——会写入它），透过字段的写入照旧合法；诊断原文保留（``cannot reassign `P.x` — a `const` field is not reassignable``，`P` 为所有者类型） |
| float math surface | 浮点数学表面 | the float primitives' own ambient member surface——`x.sqrt()` 无需 `use`，宽度随接收者（receiver → 接收者）；编译器降级为逐宽度 CallNat，引擎执行；`atan2` 的接收者是 `atan2(y, x)` 的 `y`，`signum` 保持 JS `Math.sign` 法则（±0 保持 0，NaN 穿透）；常量是 core 的 `math` 家族（`use core::math::{ PI }` 或限定 `core::math::PI`），仅 f64 |
| glob (RETIRED) | glob | the `*` use leaf is gone from the grammar — a historical mention only, in the retirement notice on modules-and-visibility; 保留不译 |
| backpressure | 背压 | the stream lane is bounded → 流链路是有界的；the producer parks → 生产者停放；the budget gate → 预算门（`HttpBodyWriter::DEFAULT_STREAM_BUDGET_BYTES` stays code）；stands the gate down → 让门收班 |
| flow control | 流量控制 | TCP flow control end to end → 端到端的 TCP 流量控制；the socket fills → 套接字填满 |
| wire-abort | 线路中止 | cancel drops the response, the connection closes → 取消丢弃响应，连接关闭；between chunks → 数据块之间；the sticky mark → 粘性标记 |
| chunk | 数据块 | one chunk per await → 每次 await 一个数据块；push_chunk stays code；the queued chunks stay readable → 已排队的数据块仍可读 |
| drain | 排干 | `body()` 在一个 future 里排干其余响应体；the drain is exempt → 排干依法豁免；an empty drain → 空排空 |
| one-shot law | 一次性法则 | body xor stream per response → 每个响应 `body()` 与 `byte_stream()` 二选一；a late/second taker degrades → 迟到的或第二名的取用者退化 |
| sticky | 粘性 | the sticky read failure → 粘性读取失败；non-nil and stays → 变为非 nil 并保持 |
| seam | 接缝 | the swappable-backend seam → 可换后端接缝；feature-free → 不依赖特性；`HttpBackend`/`pkg_over` stay code |
| probe | 探针 | the between-chunk cancel probe → 数据块之间的取消探针；`cancelled()` stays code |
| settle | 结算 | the settle handle → 结算句柄（`HttpFixture` stays code）；settle the dues → 结算到期的 |
| park | 停放 | the parked pump → 停放的泵；park/resume → 停放/恢复；a parked frame → 停放的帧 |
| last-write-wins | 后写者胜 | a double complete is NOT loud → 双重完成不会响；the second answer overwrites the slot → 第二个应答覆盖槽位 |
| field dial | 字段拨盘 | the per-field visibility stamp（`FieldVis` stays code）riding the surface rows——每个被承载的类字段一行可见性（pub / pub(pkg) / pub(super) / private）；struct 字段在盖章处即为 `Pub`（总是公开的豁免）；cross-package 的门只认 `pub` → 跨包的门只认 `pub` |
| driving protocol | 驱动协议 | `run_until_idle`/`Wait`/`Idle` stay code；drive to idle → 驱动到空闲；the parking policy → 停放策略（对照 park → 停放）；idle or trap are the only exits → 唯一的出口是空闲或陷阱 |
| wake cell | 唤醒单元 | the machine's ONE wake cell（`HostWakes` stays code）→ 机器的唯一唤醒单元；a settle bumps the cell → 一次结算让单元计数前进；park on the cell → 停放在唤醒单元上 |
| sugar (the mint-and-hand-in macro) | 糖宏 | `register_async!`/`pkg_async_fn!` stay code；the sugar mints the completer and hands it in → 糖宏铸造 completer 并交进来；the body never mints → 函数体绝不自行铸造 |
| hang guard | 挂起守卫 | a never-completing host worker hangs the run by law — no budget, no hang guard → 永不完成的宿主 worker 依法让运行挂起——没有预算，也没有挂起守卫 |
| raw door | 原始门 | the raw doors under the protocol → 协议之下的原始门（door → 门，同 mount door → 挂载门）；hand-drive → 手工驱动 |
| the ONE mint | 唯一的铸造入口 | mint → 铸造（见 mint (verb)）；`Completer::with_wake` stays code |
| assert | 断言 | the postfix nil assert `e!` → 后缀断言（`e!` stays code）；one `?` layer per `!` → 每层 `!` 剥掉一层 `?`；the assert never traps inside a true guard → 为真的守卫内断言不会触发陷阱 |
| peel | 剥掉一层 | `?T → T` peels one `?` layer → `?T → T` 剥掉一层 `?`；the peel is never implicit → 解包从不隐式（只有显式断言） |
| deref | 解引用 | dereference → 解引用（既有译法）；auto-deref → 自动解引用（旧法已废——现在只有显式断言 `e!`） |
| guard | 守卫 | the `f != nil` guard → `f != nil` 守卫；the guard idiom → 守卫惯用法；no flow typing → 没有流类型化 |
| reconnect / reconnection time | 重连 / 重连时间 | the pkg OWNS the connection → 包拥有连接；"Reconnect is the pkg's" → 重连是包的事；the delay is the last `retry:` seen → 延迟是最后一次见到的 `retry:` |
| terminator | 终止符 | `\r\n` and lone `\r` are one terminator each → `\r\n` 与单独的 `\r` 各是一个终止符；undecided trailing CR → 未决的尾随 CR |
| blank line | 空行 | dispatch happens only on a blank line → 只在空行上分派（dispatch → 分派，同既有行） |
| pending frame | 悬挂帧 | a pending frame at stream end is never dispatched → 流末尾的悬挂帧绝不分派 |
| observability readback | 可观测回读 | `last_event_id()`/`retry_hint()` stay code；surface for looking, not threading → 供查看，不供穿线 |
| carried buffer | 携带的缓冲 | the spec's last event ID buffer → 规范的末次事件 ID 缓冲；an empty `id:` value CLEARS it → 空值清空它 |
| depot | depot | 保留不译（rut 的依赖概念：依赖被放入、按 pin 读回、可驱逐的所在；`Depot`/`FileDepot`/`MemDepot` stay code）；对照 global dep store → 全局依赖存储（depot 承载的正是它） |
| home | home | rut 的全局家目录：`rut_home()` stays code（`$RUT_HOME` 可覆盖，默认 `~/.rut`）；the home is explicit → home 仍然显式；the real home → 真实 home |
| receiver | 接收者 | the method's `self` parameter（`self` stays code）；the receiver is explicit → 接收者显式拼写；a self-bearing member → 带 `self` 的成员；the receiver slot → 接收者槽位 |
| member value | 成员值 | the function value at `Type::member` → `Type::member` 处的函数值；`T::m` stays code；no bound form → 没有绑定形式（接收者作第一参数） |
| function value | 函数值 | a 0-capture code pointer → 零捕获的代码指针；copyable → 可复制；对照 closure → 闭包 |
| typeid (RETIRED) | `typeid`（已废止） | the v3 vocabulary amended the spelling away — the keyword became `__builtin_typeof`（见下一行）；historical mentions only |
| __builtin_typeof | `__builtin_typeof` | stays code；`__builtin_typeof T` stays code（编译器内部词：the compiler's internal word, a raw id → 编译器的内部词、一个裸 id；spellable only inside core/core_host → 只在 core/core_host 内可拼写；类型同一性值无公开拼写，问题走 `is_same_type` / `type_of`） |
| typeof (RETIRED) | `typeof`（已废止） | the type-position inference died with the v3 vocabulary — `TyRef::Typeof` 与解析车道整体删除；historical mentions only |
| dead-arm pruning | 死分支剪除 | the if lowerings drop the folded condition's dead arm（arm → 分支）；the dead arm neither compiles nor typechecks → 死分支既不编译也不类型检查；live arm → 活分支 |
| the static type question | 静态类型问题 | `core::ty::is_same_type<T, U>()` 是它的唯一拼法（无门——不读表）；the erased question → 擦除后的问题（`opaque::downcast<T>`）；erasure box → 擦除盒 |
| the manifest gate | 清单门 | the reflection is opt-in per package — `builtin: { reflect: true }` stays code；json declares it, consumers declare nothing → json 声明、消费者零声明（被 json 反射 ≠ 使用 reflect）；source-compile only → 只在源编译设门 |
| kind walk | 形态走查 | the walker's shape knowledge is the kind walk → walker 的形状知识就是形态走查（`Kind` stays code） |
| view box | 视图盒 | a `Value` is a view box over a rut value → rut 值之上的视图盒（box → 盒，同擦除盒）；view → 视图 |
| construction door | 构造门 | total construction → 全量构造；`of_struct` 等门名 stays code |
| recovery door | 恢复门 | the typed recovery door → 类型化恢复门；recovery → 恢复；a miss answers `nil` → 失配答 `nil` |
| read door | 读门 | read doors answer `nil`/`false` on a miss → 读门在失配时答 `nil`/`false`（door → 门） |
