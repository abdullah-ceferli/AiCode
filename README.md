# AICode 2.0

A small programming language implemented in Rust for models that generate text. A file can hold one function or a group of named functions. A model can read just the function it needs and the signatures it calls, change one file, and get a precise compiler or test error back.

AICode handles Unicode text, signed integers, finite floating-point numbers, booleans, typed lists, string-keyed dictionaries and nested JSON. The host chooses which files, network destinations and database a program can access. Direct and mutual recursion use explicit return types. Model compatibility and first-try accuracy need separate evaluation on the models you intend to use.

## What's new in 2.0

Write JSON APIs in ordinary `.ai` functions. The Rust host compiles the project and its [route table](examples/web/routes.json) once at startup. Use the [web example](examples/web) with the Windows binary from the project root.

```powershell
.\aicode.exe --locked routes examples/web
.\aicode.exe --locked request examples/web GET '/hello/Bak%C4%B1?greeting=Salam'
.\aicode.exe --locked --db notes.db serve examples/web 8080
```

The second command returns `Salam, Bakı` without opening a socket. The third starts a local server. Open [the health endpoint](http://127.0.0.1:8080/health) or try these commands in a second PowerShell window.

```powershell
$uri = 'http://127.0.0.1:8080/notes'
Invoke-RestMethod -Method Post -Uri $uri -ContentType 'application/json' -Body '{"text":"First note"}'
Invoke-RestMethod -Uri $uri
```

The example trims input, returns 422 for invalid text, saves valid notes in SQLite and returns the 100 newest first. Stop with Ctrl+C. Restart after source changes. Use `python benchmarks/v20/verify.py` to check routing and database persistence with a temporary database.

### Write your own route

Create a directory containing these two files. An existing project can also use a route table with functions across multiple files.

**routes.json**

```json
{"routes":{"GET /hello/:name":"hello"}}
```

**hello.ai**

```text
json req
set name as str get get req "params" "name"
return cat "Hello, " name
```

Run `aicode request DIR GET /hello/Ada` and expect `{"ok":true,"result":{"status":200,"body":"Hello, Ada"}}`. Use `aicode guide web` for the compact AI prompt. The default prompt is unchanged.

- An entry such as `"POST /notes":["validate","createNote"]` runs middleware before the final handler. Top-level `"middleware":["guard"]` runs first on every matched route.
- Middleware can return `true` to continue, `false` for 403, `{"next":data}` to set the next function's `req.context`, or an explicit response. See [notes.ai](examples/web/notes.ai).
- A handler takes no inputs or `json req`. Read fields with `get req "body"`, `get req "query"` and similar expressions. Return a value for 200 or construct an object containing `status` and `body`.
- Database access needs a host grant. Middleware and the handler share a transaction for that request. Responses below 400 commit. SQL errors that escape the app, invalid responses and 4xx/5xx results abandon the transaction. External file and network effects cannot be rolled back. Use a SQLite file for persistent data. The notes example uses SQLite syntax. Other apps can use `--mysql ENV_NAME` with MySQL statements.
- `serve` is a loopback HTTP/1.1 development server with four workers, JSON responses and same-origin browser checks. It does not provide TLS, authentication, static hosting, cross-origin access or WebSockets. Use only trusted projects. For a separate browser frontend, proxy the API through the same origin. See the [protocol](PROTOCOL.md) for the exact request contract and limits.

Rust hosts can embed `aicode::web::App` and reuse the same routing and middleware through `App::compile` and `App::dispatch`. Native `build` and `export` continue to target individual programs. The server runs through the AICode host.

## What's new in 1.9

Publish an AICode library to a **local registry folder** and install a specific release into a project. The registry works offline. Its location is supplied by the caller with `--registry DIR` before the command. The compiler never publishes to an external service.

### Try the included projects

The [prices library](examples/registry/prices) calculates a total in cents. The [cart](examples/registry/cart) has a lockfile and a bundled copy of prices 1.0.0. These checks run immediately.

```powershell
.\aicode.exe --locked test examples/registry/cart
.\aicode.exe --locked run examples/registry/cart '{"price":250,"qty":3}'
```

The three cases pass and the second command returns 750. To publish prices and link it to a fresh app, run the commands below once from the repository root. Use new folder names if these already exist.

```powershell
.\aicode.exe --registry local-registry publish examples/registry/prices prices
.\aicode.exe --registry local-registry search pri
.\aicode.exe init demo-app
.\aicode.exe --registry local-registry add demo-app 'reg:prices@^1.0.0'
.\aicode.exe --locked run demo-app::prices.total '{"price":250,"qty":3}'
```

- `aicode version DIR 1.1.0` sets a project's numeric version. `publish DIR NAME` checks the top-level `.ai` files, bundles their installed dependencies and writes `NAME/1.1.0.json` to the selected registry. Each version can be published only once. The registry needs a filesystem that supports hard links. Review the source files before publishing. All top-level `.ai` files and bundled library code are included.
- `reg:prices` and `reg:prices@latest` select the highest numeric version. `reg:prices@1.0.0` selects one exact version. `reg:prices@^1.2.0` permits newer 1.x releases starting at 1.2.0. `^0.2.0` stays within 0.2.x and `^0.0.3` selects only 0.0.3. Use `p=reg:prices@1.0.0` for the alias `p`.
- `add` installs the selected release immediately. With `--registry DIR`, running or checking a managed project automatically restores missing registry snapshots at the exact pinned version. A changed snapshot fails verification. Use `--registry DIR install APP` to repair it from the matching release. Run `--registry DIR update APP prices` to select a newer compatible version.
- Ordinary runs use the installed snapshots. SHA-256 pins detect changes after installation. Choose a trusted registry for the initial install. Package commands do not execute install hooks.

## What's new in 1.8

Each named environment shares the project's source and has its own manifest, lockfile and package snapshots. No shell activation is needed. To try an isolated change in a new project, use the following commands.

```powershell
.\aicode.exe init env-demo
.\aicode.exe add env-demo std:math
.\aicode.exe env env-demo dev
.\aicode.exe --env dev add env-demo std:stats
.\aicode.exe --env dev --locked test env-demo
.\aicode.exe env env-demo
```

The default environment still contains just `math`. Named environments live under `.aicode/envs/NAME/`. This repository ignores those local copies in Git. Use `--env NAME` before the command to select one. Use lowercase ASCII names with digits or underscores, starting with a letter or underscore. Relative library paths stay relative to the project root.

New projects get an `aicode.lock` with exact pins and hashes of the direct and transitive library sources. Keep it with `aicode.json`. Older projects work without one. Run `aicode lock DIR` to create a lock from verified installed packages. Review manifest changes before replacing a lock. `--locked` requires a matching lock and forbids dependency edits and temporary `--lib` overrides. It allows restoration of the already pinned versions.

Run `aicode guide env` or `aicode guide registry` for short AI prompts. The [integration check](benchmarks/v19/verify.py) runs the complete publish, restore and isolated update workflow in a temporary folder.

### Keeping build storage small

Rust tests omit debug symbols and incremental caches. Run `.\build.ps1 -Test -Trim` to run the suite, build the release and remove AICode’s own Cargo test artifacts. Shared dependency caches, release programs and non-Cargo files stay in place. Subsequent tests rebuild the trimmed artifacts.

## What's new in 1.7

Independent calls can run concurrently on bounded Rust worker threads. This example returns 25.

```text
async fn square int n -> int return mul n n end
fn main
  spawn a call square 3
  spawn b call square 4
  return add await a await b
end
```

- Declare a standalone `async fn`. Use `await call square 3` to evaluate a single call inline. To overlap work, start both calls with `spawn` before awaiting either one. Each worker receives a snapshot of its arguments.
- Spawn at the top level of a function. Each task needs a fresh name and one unconditional `await`. Use `try await job catch err 0` to recover from a worker error. Branches and loops cannot contain task handles. The runtime joins outstanding workers before leaving a function, including on errors.
- A run can start at most eight workers. Each reserves up to 100,000 steps, 10,000 collection items, 1 MiB of text, two network calls and 16 file operations from the remaining run budget. Awaiting returns unused capacity. Workers can read granted files and use explicitly granted network origins. They cannot write files, access the database or spawn more workers. Keep transactions and file updates on the calling thread.
- Thread startup costs time. Use workers for independent requests or substantial work. The [HTTP example](examples/parallel_http.ai) fetches two URLs and returns status codes in input order. Grant each origin with `--net`. The [pricing example](examples/parallel.ai) handles failures from each worker separately.

```powershell
.\aicode.exe guide async
.\aicode.exe test examples/parallel.ai
.\aicode.exe run examples/parallel.ai '{"left":2,"right":5,"qty":3}'
```

## What's new in 1.6

Optional values use JSON. `none` represents `null`. Use `some 0` to wrap a value, `present value` to test it and `unwrap int value` to read it as a specific type. False, zero and empty strings are present. Wrapping a JSON null still gives none.

```text
json data
set value try get data "count" catch e none
return if present value unwrap int value 0
```

For `{"data":{"count":0}}` the result is zero. A missing field takes the fallback. Write `try EXPR catch err FALLBACK` when both expressions return the same type. Only the selected path runs. For several statements use a block like this one.

```text
int n
set message "OK"
try
  if lt n 0
    throw "Negative quantity"
  end
catch err
  set message as str get err "message"
end
return message
```

The error object has `code`, `message` and `path`. A catch can handle application errors such as missing keys, invalid JSON, failed assertions and division by zero. Compiler errors, host permission failures, resource limits and database errors still stop the run. Completed assignments and external effects are preserved. A catch is not a rollback. Declare variables before the block if you need them afterward and keep one final `return`.

Run `aicode guide errors` or `aicode test examples/recovery.ai`. See [tests and measurements](benchmarks/v17) for interpreter and native checks. Existing compact programs that use the new operation names as variables may need to rename those variables.

## What's new in 1.5

Traits and interfaces let different types implement the same methods. A generic function can then use either type. For example, this program returns 750.

```text
trait Priced fn total int n -> int end
class Item private int price end
impl Item
  public fn new int p assert ge p 0 return make Item p end
end
impl Priced for Item
  fn total int n -> int return mul self.price n end
end
fn quote<T:Priced> T item int qty -> int return item.total qty end
fn main return call quote<Item> Item.new 250 3 end
```

The [pricing project](examples/pricing) splits the contracts, implementations and caller across three files. Change `deal` to `true` to charge for two of the three items and return a total of 500.

```powershell
.\aicode.exe guide traits
.\aicode.exe api examples/pricing
.\aicode.exe test examples/pricing
.\aicode.exe run examples/pricing '{"price":250,"qty":3,"deal":false}'
```

- `trait` and `interface` mean the same thing. List one or more `fn` signatures with return types, then one closing `end`. Write `impl Priced for Item` in the file that defines `Item`. Required methods must be public and match the parameter types and result. The receiver `self` is implicit.
- Put up to eight distinct capitalized type parameters on a standalone function, such as `fn first<T,U> T x U y -> T return x end`. Supply concrete types explicitly, as in `call first<int,str> 3 "abc"`. A bound like `T:Priced` requires a declared implementation. Each concrete combination is compiled once per project. Template bodies are checked as calls instantiate them. Generic classes and automatic type inference for calls are outside this release.
- Visibility defaults to `public`. A `private fn` outside an implementation is local to its file. A private field or method can be used by the owning type's implementations. Define a public constructor to initialize private fields. This is a source-level check. Class values are still JSON objects and serializing them includes private fields. Keep secrets out of serialized values.
- Run `aicode guide traits` for a compact example. The default guide stays unchanged. Type `trait`, `interface` or `generic` in VS Code for the new snippets.

## What's new in 1.4

A class groups typed fields with a constructor and instance methods. Run `aicode guide classes` for a short model prompt. In the [cart project](examples/cart), the class and its methods live in [models.ai](examples/cart/models.ai).

```text
type Cents int
class Item str label Cents price end

impl Item
  fn new str label Cents price
    assert ge price 0
    return make Item label price
  end

  fn total int qty -> Cents
    assert ge qty 0
    return mul self.price qty
  end
end
```

The [entry file](examples/cart/main.ai) imports the definitions and calls the constructor and method.

```text
use models
fn main Cents price int qty -> Cents
  set item Item.new "tea" price
  return item.total qty
end
```

```powershell
.\aicode.exe run examples/cart '{"price":250,"qty":3}'
.\aicode.exe test examples/cart
.\aicode.exe api examples/cart
.\aicode.exe context examples/cart Item.total
```

The first command returns 750 cents. The same project runs from the bundled `cart.exe`. See the [token and timing comparison](benchmarks/v14/README.md).

### Using classes

- `class Point int x int y end` gets a positional constructor. Write `set p Point.new 3 4` and read `p.x`. The class travels as a JSON object with exactly the declared fields.
- Define a custom constructor as `fn new` in the class's `impl`. It takes explicit arguments, has no implicit receiver and returns the owning type. Use `make` to initialize the fields in order. When a class has a custom constructor, use `Type.new` outside its implementation. A JSON input or cast checks the field contract without running constructor code. Put any rules for external data at the input boundary.
- Define methods in an `impl` in the same file as the class or struct. Methods have a read-only first argument called `self`. Inside methods, use `self.price` or call another method such as `self.total 2`. Return an updated value to represent a state change. Instances have value semantics. There is no inheritance or access control in v1.4.
- Prefix arguments follow a method name. Both `item.total 3` and `Item.total item 3` work. A receiver can be a typed input or a local bound to a constructed value, named return, typed field or explicit `as` conversion. Use `-> ClassName` for methods and ordinary functions that return an instance for further method calls. Recursive methods require an explicit result type.
- Use `aicode api` to see qualified method names with the receiver listed first. A session body edit such as `{"body":{"Item.total":"return mul self.price qty"}}` keeps the receiver and declared parameters. Edit class declarations and import lists in the source file and reload the project.

### Sharing definitions

Place `use models` at the top of a file to import the types visible in `models.ai`, including their methods. A shared file may contain only type declarations. Imports precede local declarations and `fn` blocks. Compile the project directory or use a project with an `aicode.json` manifest. A single file read on its own has no sibling sources.

Imports stay in the current project or library namespace. They share aliases, enums, structs and classes. File constants stay local. Imports can be transitive. Importing the same definition through two files is allowed. The compiler rejects ambiguous definitions, missing imports and cycles. The limit of 32 types visible per file includes imports. Method names are unique per type name within a project or package namespace.

## What's new in 1.3

Declare types before the first `fn` in a compact file. For a short model prompt use `aicode guide types`.

```text
type Id int
enum State Ready Sent end
struct Parcel Id id State state end

fn main -> Parcel
  return make Parcel 7 State.Sent
end
```

Save as `demo.ai` and run `.\aicode.exe run demo.ai`. The result is `{"id":7,"state":"Sent"}`. The [shipment example](examples/shipment.ai) takes a parcel as input and calls a helper.

```powershell
.\aicode.exe test examples/shipment.ai
.\aicode.exe describe examples/shipment.ai
.\aicode.exe run examples/shipment.ai '{"parcel":{"id":7,"state":"Ready","weight":4}}'
```

- `type Id int` gives a built-in type an alias. An Id and an int have the same representation and operations.
- `enum State Ready Sent end` defines a set of case-sensitive strings. Use `State.Ready` or `State.Sent` in expressions. Compare them with `eq`.
- `struct Parcel Id id State state end` declares the exact fields of a JSON object. `make Parcel 7 State.Ready` takes values in field order. Use `Parcel.id p` to read a field, or `as Parcel raw` to validate JSON. A typed field can contain a previously declared struct, an enum, a list, a dictionary or arbitrary JSON.
- Type names are local to a file and shared by its functions unless explicitly imported elsewhere. Declare up to 32 types, in dependency order. A function in another file can still call a typed function with compatible values. The callee checks the contract.
- Constructors check storage types at compile time. The runtime validates structure and enum membership on typed parameters, explicit conversions, field reads and declared returns. Structs use structural typing. Ordinary JSON mutations can change their shape, so declare `-> Parcel` to check a returned object. Without an annotation the inferred return type is the underlying built-in type.
- `api`, `describe` and focused edits retain declared names. `describe` includes the definitions. `body` keeps the signature. Edit shared declarations in the source file and reload the project.

The [native comparison](benchmarks/v13/verify.py) runs the same inputs through the included `shipment.exe` and the interpreter.

## What's new in 1.2

Native builds specialize pure integer and boolean calculations. This includes a single top-level range, integer list or paired list loop, with checked arithmetic and conditional branches. Eligible exports use borrowed input arrays, fixed-size registers and a conservative bound on execution steps. The regular generated path handles unsupported programs and reproduces diagnostics after a failed check. Calls and I/O always use the regular path. Re-export or rebuild existing programs to pick up the change.

See the [comparison against handwritten Rust and v1.1](benchmarks/v12/README.md).

## What's new in 1.1

### Several functions in one file

Keep a single function in its own file as before, or group related functions with `fn NAME ... end`. In the [factorial example](examples/factorials.ai), `main` checks the input and calls a helper defined later. The helper calls itself until it reaches the base case.

```text
const ONE 1

fn main int n
  assert ge n 0
  return call factorial n
end

fn factorial int n -> int
  return if le n ONE ONE mul n call factorial sub n ONE
end
```

Try these PowerShell commands from the release folder.

```powershell
'{"n":6}' | .\aicode.exe run examples/factorials.ai -
.\aicode.exe test examples/factorials.ai
.\aicode.exe api examples/factorials.ai
'{"n":5}' | .\aicode.exe run examples/factorials.ai::factorial -
'{"n":6}' | .\factorials.exe
```

The first and last commands return 720. Calling the helper directly with 5 returns 120. The Windows package includes the standalone executables. You can also build them from source with `aicode build`.

- Use `main` as the default entry point. Each named block closes with its own `end`, including after the final `return`. A nested `if`, `each` or `range` statement has a separate `end`. An inline `if` expression takes three arguments.
- In a grouped file, `fn` separates declarations. Use a different variable name inside those blocks. Quoted words and comments are preserved as text or ignored as appropriate. The order of declarations does not affect calls.
- A directory can mix both file formats. All function names must be unique within the project or library. A grouped file exports its block names directly. Use `call name args` within the same project and `call alias.name args` for a linked library.
- In checked sessions, target a function by name. Supply the contents between `fn NAME` and its closing `end` for a full `edit`. A `body` edit keeps the parameters and any return annotation. Shared file constants stay in scope. To change the file declarations themselves, edit the file and restart the session.

### Recursion between files

Open [main.ai](examples/parity/main.ai) and [odd.ai](examples/parity/odd.ai). The functions `even` and `odd` take turns subtracting one. At zero, `even` returns true and `odd` returns false.

```powershell
'{"n":12}' | .\aicode.exe run examples/parity -
.\aicode.exe test examples/parity
'{"n":5}' | .\parity.exe
```

The first result is true. The last is false. Every function in a recursive cycle needs an explicit `-> TYPE` after its inputs. Outside a cycle this annotation is optional. The compiler checks the declared return type and each argument. For an unwrapped standalone function, use `call main` to call itself. In a directory the implicit name comes from the filename.

The depth limit is **32 active functions including the entry point**. All calls share the same step and allocation budgets. A missing base case can raise `call_depth`, and excessive work can raise `step_limit`. For long counts, prefer a loop. The parity example is deliberately recursive to demonstrate calls across files.

### Constants

`const NAME expression` creates a read-only local value. The expression runs once when execution reaches the declaration. A local inside a loop is initialized once on each iteration. A collection bound with `const` cannot be mutated. Use `set` to copy it to a fresh variable if you need a writable copy.

```text
int price
const RATE 15
const discount div mul price RATE 100
return sub price discount
```

Before the first `fn` in a grouped file, a `const` declaration accepts an integer, finite float, boolean or quoted string literal. Its value is available in every function in that file. File constants cannot be redeclared as inputs. Expanded file constants count toward the project and instruction limits. These declarations and named function blocks use compact source. The JSON instruction format is unchanged.

### Editor and verification

The local [VS Code extension](vscode-aicode/README.md) adds highlighting, folding, indentation and snippets for `fn` and `const`. Use `aicode guide project` for a short model prompt. Run `python -I -B benchmarks/v11/verify.py` to compare the two Windows demos with the interpreter and independent Python calculations, including overflow and depth errors. See the [verification results and timings](benchmarks/v11/README.md) for the comparison with v1.0.

## First stable release · 1.0

### Try it on Windows

From the extracted folder, open PowerShell and run the following commands. The Windows x64 compiler includes the runtime and 27 self-checks. Running these examples needs no API key, Python installation or Rust toolchain.

```powershell
.\aicode.exe selftest
.\aicode.exe describe examples/order
.\aicode.exe test examples/order
Get-Content examples/order/checked.jsonl | .\aicode.exe session examples/order --test
```

The order program accepts `prices` (a list of integers) and `percent` (an integer). It calculates the total in cents, including shipping. The [four session requests](examples/order/checked.jsonl) check the original code, change the shipping threshold from `lt due 5000` to the equivalent `le due 4999`, check free shipping at 5,000 cents and print the revised function. The edit rebuilds two functions and passes all seven cases. It leaves the files unchanged.

### Check each edit against the whole suite

Run `.\aicode.exe session examples/order --test` to load `cases.json` once. Paste these requests one line at a time.

```jsonl
{"body":{"shipping":"return 0"},"run":"shipping","input":{"due":0},"expect":0}
{"run":"shipping","input":{"due":1}}
{"test":true}
```

The first request passes the one check it supplies. The full suite catches an incorrect order total in `/cases/1`. AICode rejects the edit and keeps the previous function. The next request returns 499, and the last one reports seven passing cases. The process exits with a failure status after this intentional rejection.

| Command | Behavior |
| --- | --- |
| `aicode info` | Show compiler version, protocol number, types, limits and session operations as JSON. |
| `aicode describe SOURCE` | Compile without executing. Report the named input types, output type and static I/O summary. Use `api` for positional call order. |
| `aicode test SOURCE` | Discover the cases file. An explicit second path still takes precedence. |
| `aicode session DIR --test` | Load the default suite once. Check every staged edit against the entry point. |
| `aicode session DIR::NAME CASES` | Use a specific function and cases file for edit checks. |
| `aicode selftest` | Run six embedded programs covering typed lists, calculations, dictionaries, nested JSON and error handling. |

A project uses `cases.json` for `main` and `NAME.cases.json` for `DIR::NAME`. A standalone `FILE.ai` or `FILE.json` uses `FILE.cases.json`. A project's `main.ai` next to `aicode.json` uses the project's `cases.json`. Supply an explicit file when testing source from stdin. A new project directory created with `init` includes one passing case.

A checked session tests the entire staged project for `edit`, `body`, `patch` and `fix`. A failed check rejects all changes in that request. Send `{"describe":"main"}` to inspect accepted code or `{"test":true}` to rerun the cached suite. Restart the session to reload a changed cases file. A plain session without a suite keeps its previous behavior. Sessions have no program access to files, networks or databases. Use `test` with explicitly granted access for integration tests.

### Compatibility and measurements

The [version 1 contract](PROTOCOL.md) documents the stable commands, JSON responses and error handling. Version 1.0 accepts existing v0.9 source and package pins. The test runner now validates the entire cases document before executing the first case.

In a [local replay on a 993-function project](benchmarks/v10/README.md), 40 edits with four checks each took 680 request tokens with a saved suite, down from 4,520. Including the suite text once brings the total to 759. This measures editor requests and local feedback time. Model generation speed and accuracy need separate testing.

## Runtime and access in 0.9

### Inspect a program before granting access

```powershell
.\aicode.exe audit examples/sync.ai
.\aicode.exe audit examples/inspect.ai
.\aicode.exe --fs-read examples/analytics run examples/inspect.ai
```

The first audit finds one HTTP fetch, two SQL writes and a query. The second finds only a JSON file load. The [read-only example](examples/inspect.ai) sums the two scores in `samples.json` and returns `8.0`.

`audit SOURCE` compiles the entry point, follows calls into libraries and reports the number of reachable functions. Under `operations`, each `count` is a number of instruction sites and `first` is the first location found. Branches count even when skipped at runtime. A shared function is inspected once and unused functions are excluded. The command never executes the program. It reads source and package files as usual. It cannot determine runtime destinations, request counts or whether a program is safe.

For projects, use `{"audit":"main"}` inside a session to inspect the current in-memory code. Rust hosts can call `program.audit()`. The same library flags as `check` are supported, for example `aicode --lib stats=std:stats audit examples/analytics`.

### Limit data access

- `--fs-read DIR` allows `exists`, `read` and `load`. Writes, appends and saves fail with `files_read_only`.
- `--db-read FILE` allows queries against an existing SQLite file. It never creates a missing database. The runtime opens SQLite read-only, turns on query-only mode and rejects `exec` with `database_read_only`. The in-memory database needs `--db :memory:`.
- Choose at most one file grant and one database grant per invocation. These flags work for interpreted and newly exported programs. For MySQL, scope privileges using the MySQL account. Network access is separate. An allowed destination could receive data the program can read.
- HTTP requests reject duplicate header names even when their capitalization differs. This returns `http_options` before sending the request.

### Faster list calculations

The interpreter recognizes common typed sums and products, integer sums of squares, simple filtered integer sums, and integer dot products. It preserves operation order, overflow checks and execution limits. More complex expressions still use ordinary instructions. The input reader also handles float and boolean lists with less overhead.

See the [timings and compatibility checks](benchmarks/v09/README.md) for all seven workloads and a way to rerun the comparison. These are local runtime and regression tests. Testing AI coding speed and accuracy across different models remains open.

## Editing in 0.8

The editor session now indexes callers and stages only the functions affected by a change. A failed check discards the candidate. `brief` reduces repeated context, `patch` sends an exact replacement, and `fix` can correct a limited set of compiler errors. The compiler does this locally, without a model or API key.

### Try a checked edit

The [tiers example](examples/tiers) calculates discounted prices in integer cents. From the release folder, run these PowerShell commands.

```powershell
.\aicode.exe brief examples/tiers bronze silver gold platinum
Get-Content examples/tiers/session.jsonl | .\aicode.exe session examples/tiers
.\aicode.exe test examples/tiers examples/tiers/cases.json
```

The first command shares one template across the four functions. The `@` line gives the common code and output type. Each line beginning with `:` gives a function name followed by the values to substitute for bare `?` slots from left to right. Quoted text is one word. Unshared functions appear as a name, packed code and return type. Direct dependencies appear as signatures. Use `focus` for separate source bodies or `context` to see callers.

```text
@ int price assert ge price 0 return div mul price ? 100 -> int
: bronze 95
: gold 85
: platinum 80
: silver 90
```

The [session input](examples/tiers/session.jsonl) changes silver from 90 to 88 percent and corrects two typos in gold. With a price of 2,000 cents, silver returns 1,760 and gold returns 1,680. The last command checks the original files. The session never saves its edits automatically.

| Session request | Behavior |
| --- | --- |
| `{"brief":["silver","gold"]}` | Read similar functions as a template when this reduces the output size in bytes. |
| `{"patch":{"silver":["90","88"]},"run":"silver","input":{"price":2000},"expect":1760}` | Replace one unique sequence of 1–128 complete words, then check the result before accepting the edit. |
| `{"fix":{"gold":"int price retrun div mul prcie 84 100"},"run":"gold","input":{"price":2000},"expect":1680}` | Submit one full function for correction. The response lists each change. |
| `{"source":"gold"}` | Read the complete current source of a function, including accepted in-memory changes. |

A patch can target several functions in one request. Each function gets one pair of single-line fragments. Matching respects quoted strings and ignores layout. An empty replacement removes the matching words. A repeated match, missing match or a comment inside the matched span rejects the request. If you change many words, a `body` or `edit` request may be shorter. Run `aicode guide edit` for a short prompt covering these tools.

### Preview and apply a repair

```powershell
'int price retrun add prcie 5' | .\aicode.exe fix -
.\aicode.exe fix examples/positive.ai examples/positive.cases.json
```

The first command returns `int price return add price 5` and a list of changes. The second checks a working file against its cases and reports no changes. For files that call siblings, initialize that project with `aicode init DIR` first. Standard and local packages use the same manifest or `--lib` flags as `run`.

By default, `fix FILE [CASES]` returns a JSON preview with `written` set to false. Supply `--write` last to replace a changed, writable `.ai` file after it compiles and any supplied cases pass. For example, `aicode fix fee.ai fee.cases.json --write`. File, network and database access stay disabled during repair checks. A failed or ambiguous repair leaves the original file untouched.

The repair pass can correct nearby spellings of statements, pure operations, declared names and linked functions, or insert a missing `end` before the final return. It tries up to three corrections and recompiles. If multiple spellings are possible, it can choose a unique compiling candidate among up to six alternatives. Review the changes and use representative cases. A successful compile cannot establish that the result matches your intent. Valid code with a logic error is left unchanged.

### Measured results

On the 333-function pricing fixture, `brief` reduced four similar functions from 107 to 59 tokens. The four different functions in the order example went from 94 to 90. Median time to check the same prepared body edit dropped from 0.46 ms in v0.7 to 0.28 ms in v0.8. These are local session timings. The [benchmark report](benchmarks/v08/README.md) separates validation time from token counts and explains the test setup.

## Packages in 0.7

Create a compact project with `init` and link a library once with `add`. The compiler remembers the exact sources in the project. Both the five built-in packages and local dependencies work offline. Use a trusted local folder as your package source. This release has no public registry or download step.

### Try it in PowerShell

From the release folder, run the [insights project](examples/insights/main.ai). It extracts scores and cities from JSON records, preserves the first occurrence of each city, then returns the average and range.

```powershell
.\aicode.exe list examples/insights
.\aicode.exe run examples/insights '@examples/insights/input.json'
.\aicode.exe test examples/insights examples/insights/cases.json
.\aicode.exe focus examples/insights main
```

The sample returns `{"cities":["Tbilisi","Paris"],"mean":7.0,"span":6.0}`. The Windows archive includes `insights.exe`, a standalone build of the same program. It reads one JSON object per line.

For a quick calculation without a project, pass a temporary library with `--lib`.

```powershell
'return call math.gcd 84 30' | .\aicode.exe --lib math=std:math run -
```

To create a project, choose an unused folder name. A new directory gets a starter `main.ai` and matching `cases.json`. In an existing directory, `init` only creates the manifest and refuses to replace an existing one.

```powershell
.\aicode.exe init demo
.\aicode.exe add demo std:math std:stats
.\aicode.exe std stats.
.\aicode.exe api demo math.g
```

Use this in `demo/main.ai` to compute the weighted mean of two or more scores.

```text
floats scores floats weights
return call stats.weighted_mean scores weights
```

```powershell
'{"scores":[2,6],"weights":[1,3]}' | .\aicode.exe run demo -
```

The result is `5.0`. To build a native executable use `.\aicode.exe build demo out/demo`. A package adds no network, database or file access to the program. The usual host flags still apply.

### Manage packages

| Command | Effect |
| --- | --- |
| `aicode add demo std:lists txt=std:strings` | Link two built-in packages. Call `txt.join` to use the alias. |
| `aicode add demo tools=../tools` | Import the top-level `.ai` functions in a local directory. Relative paths start at **demo**, the project root. Quote the whole assignment if a path contains spaces. |
| `aicode list demo` | Print the project version, dependency sources, versions and SHA-256 pins. |
| `aicode install demo` | Verify existing snapshots and restore missing or damaged ones if the original sources match the pins. |
| `aicode update demo tools` | Accept the current version and contents of the named package. Omit the names to refresh all direct dependencies. |
| `aicode remove demo tools` | Unlink the package. Original files and old snapshots stay on disk. |
| `aicode check demo` | Check the entire project after a dependency change. |
| `aicode guide pkg` | Print just the package instructions for a model. |

The `aicode.json` manifest stores the selected package pins. New projects also use `aicode.lock` to check the complete dependency graph. It holds a three-part project version (default `0.1.0`) and up to 64 direct dependencies. Built-in packages come from the compiler. Local packages are copied as source snapshots to `aicode-packages/` under the project. Keep that directory with the manifest and lockfile when moving the project to another machine. If a local library has its own manifest, install its dependencies before importing it. Its pinned dependencies travel with the snapshot. Dependencies share one namespace, so different sources using the same alias cause a conflict. Identical shared libraries are linked once.

On a normal run, the compiler verifies snapshots without consulting the original library folders. Checksums detect changes to pinned content. Review third-party code and manifest paths before granting access or running package management commands. A snapshot may contain up to 1 MiB of serialized JSON. The linked project still has the usual 1 MiB source and 1,024 function limits. Package commands validate libraries without executing them. Applications can have incomplete source during setup, so run `check` or `test` after changing dependencies.

### Standard library

Use `aicode std` to browse 31 signatures, or `aicode std strings.` to see one group. In a project, `api DIR PREFIX` includes the aliases you selected. `focus DIR main` prints only the requested bodies and the signatures they directly use.

| Package | Functions |
| --- | --- |
| `std:math` | `clamp`, `clamp_int`, `gcd`, `hypot`, `lerp` |
| `std:stats` | `mean`, `variance`, `deviation`, `minimum`, `maximum`, `span`, `dot`, `weighted_mean`, `center` |
| `std:lists` | `unique`, `reverse`, `prefix_sums`, `frequencies`, `take`, `drop`, `index_of` for integer lists |
| `std:strings` | `join`, `nonblank`, `is_blank`, `unique`, `frequencies`, `repeat` |
| `std:records` | `numbers`, `strings`, `matching`, `index` for arrays of JSON objects |

Statistics use population variance. The minimum, maximum and span require nonempty lists. Weights must be nonnegative, have a positive sum and match the scores in length. Both `unique` functions preserve order. `lists.index_of` returns -1 when absent. `records.index` requires unique string keys. Examples for every function are in [the v0.7 tests](tests/v07.rs).

### VS Code

Install the [AICode extension](vscode-aicode/README.md) using `code --install-extension ./aicode-language-1.7.0.vsix`. Open an `.ai` file and type `std-`, then press Ctrl+Space. Each standard function has a snippet with argument names and types. These snippets use the default aliases. Add the matching package to your project before running the code.

## Networking and SQL in 0.6

AICode now supports HTTP and HTTPS requests, TCP and UDP clients, SQLite and MySQL. The interpreter and generated Rust programs use the same operations and host permissions. Compact programs that used `fetch`, `post`, `http`, `tcp`, `udp`, `exec` or `query` as variable names need to rename them.


### Run a query

```text
return query "SELECT ? AS answer" 42
```

Try an in-memory SQLite database in PowerShell. The first command returns `[{"answer":42}]`. The second runs two cases against the [notes example](examples/notes.ai).

```powershell
'return query "SELECT ? AS answer" 42' | .\aicode.exe --db :memory: run -
.\aicode.exe --db :memory: test examples/notes.ai examples/notes.cases.json
```

Choose one database per invocation. Put the flag before `run`, `batch`, `test`, `request` or `serve`, or before input to a native executable. The default gives the program no database access.

| Host flag | Connection |
| --- | --- |
| `--db :memory:` | A fresh SQLite database for each run, including each test case or batch row. |
| `--db-read notes.sqlite` | Read an existing SQLite database with `query` only. |
| `--db notes.sqlite` | A persistent SQLite file. The runtime creates it if needed. SQLite is bundled. |
| `--mysql AICODE_MYSQL` | A MySQL server configured in the environment variable named `AICODE_MYSQL`. |

For MySQL, supply a JSON object through the host environment. The expected shape is `{"host":"127.0.0.1","port":3306,"user":"app","password":"<password>","database":"demo"}`. Use a dedicated account with only the permissions your program needs. Keep credentials out of source files and command arguments. The host requires TLS except for numeric loopback addresses. Set `"tls":true` to require it on loopback too. The optional `ca` field points to a PEM certificate file. An existing server, database and account are required.

```powershell
# With the environment variable already set, this creates the notes table if needed and adds a row.
'{"note":"First entry"}' | .\aicode.exe --mysql AICODE_MYSQL run examples/notes.ai -
```

Use `exec sql params` for statements without a result set and `query sql params` to return a JSON array of row objects. Use distinct column names. Use `?` for each bound value. Pass a scalar for one parameter, a list or JSON array for several, and `[]` for none. Keep SQL text under your control. Binding values does not restrict what the SQL itself can do. The database determines which SQL dialect is accepted.

Each run opens its connection on first use. Called functions share that transaction. The runtime commits on success and drops the connection on error. MySQL schema changes, explicit transaction statements and nontransactional tables can persist even after an error. File writes and network effects also persist. SQLite blocks additional attached databases, explicit transaction control and program-supplied pragmas.

Each run allows 256 SQL statements. A statement can have up to 64 KiB of SQL and 256 parameters. A result set can have up to 128 columns, 10,000 rows and 1 MiB of data. Convert binary values to text in SQL.

### HTTP, TCP and UDP

Network access is disabled until the host supplies `--net`. Repeat the flag for each allowed destination. An HTTP origin covers every path on that origin. Include the port exactly as written in the URL. The client does not follow redirects or use proxy settings.

| Expression | Behavior |
| --- | --- |
| `fetch url` | GET a URL. |
| `post url value` | POST a JSON value. |
| `http url options` | Supply a JSON object with optional `method`, `headers`, and either `body` (UTF-8 text) or `json`. Methods are GET, HEAD, POST, PUT, PATCH and DELETE. GET and HEAD take no body. |
| `tcp "tcp://127.0.0.1:9000" "hello"` | Send text, close the write side and read the reply until the peer closes its side. |
| `udp "udp://127.0.0.1:9000" "hello"` | Send one datagram and wait for one reply from the same peer. |

The HTTP response is JSON with integer `status`, lowercase `headers` and UTF-8 `body`. This includes HTTP error responses. Check the status before decoding the body with `parse as str get response "body"`. Use `--https-ca FILE` to replace the built-in HTTPS roots with a private PEM trust file. TCP and UDP require numeric IPs and return UTF-8 text. There are 16 network calls per run, five-second timeouts, and a 1 MiB payload limit. UDP sends are limited to 65,507 bytes.

[Sync](examples/sync.ai) reads a JSON object such as `{"label":"room","amount":21.5}`, inserts it into a database and returns the readings. For a local HTTP service providing that object, run either command. Each call adds a row to `readings.sqlite`.

```powershell
'{"url":"http://127.0.0.1:8080/data"}' | .\aicode.exe --net http://127.0.0.1:8080 --db readings.sqlite run examples/sync.ai -
'{"url":"http://127.0.0.1:8080/data"}' | .\sync.exe --net http://127.0.0.1:8080 --db readings.sqlite
```

For a self-contained local test, run `python benchmarks/v06/verify.py --native ./sync.exe`. The script starts a loopback server and compares SQLite results and rollback in both runtimes. Add `--https` with OpenSSL installed to test certificate verification. Add `--mysql` with MySQL 8.0 server and client tools on PATH to test a separate, temporary local instance.

## Files, libraries and incremental checks

Version 0.5 adds nested data, local file access, named libraries and incremental project checks. All 14 types work in the interpreter and generated Rust. Projects can have up to 1,024 functions. New keywords include `json`, `as`, `parse`, `dump`, `read`, `write`, `append`, `load`, `save` and `exists`. Rename compact variables that conflict.

Try the [analytics project](examples/analytics). It reads nested records from `samples.json`, uses the reusable [statistics library](libraries/stats), and writes `report.json`. The following PowerShell example creates a fresh directory to keep the sample separate from your other files.

```powershell
$demo = New-Item -ItemType Directory -Path ("demo-" + [guid]::NewGuid())
Copy-Item -LiteralPath examples/analytics/samples.json -Destination $demo.FullName
.\aicode.exe --lib stats=libraries/stats --fs $demo.FullName run examples/analytics
Get-Content -LiteralPath (Join-Path $demo.FullName "report.json")
```

The result is `{"deviation":2.0,"mean":4.0,"name":"demo","scores":[2.0,6.0]}`. The Windows archive also includes the standalone version. Run `.\analytics.exe --fs $demo.FullName '{}'` to produce the same report. Either command replaces an existing report in that directory.

### Nested values

```text
json doc
set names map get doc "rows" row as str get row "name"
new result object
put result "names" names
put result "count" len names
return result
```

Use `json` for any JSON value, including null. Use `new o object` or `new a array` for empty containers. The type of both is `json`. `new o json` also makes an object. A JSON field can hold a typed list, dictionary or another document.

| Expression or statement | Behavior |
| --- | --- |
| `get o "key"`, `get a 0` | Read a child as JSON. Check the key with `has` when it might be absent. |
| `as int child`, `as floats a` | Validate a JSON value against an AICode type and extract it. A mismatch fails. |
| `as json xs`, `parse s`, `dump value` | Wrap a typed value, decode a JSON string or encode a value as JSON text. |
| `put o "key" x`, `del o "key"` | Insert, replace or remove an object field. `keys o` lists the keys in sorted order. |
| `push a x`, `put a 0 x` | Append to an array or replace an existing item. Indices start at zero. |
| `each x a ... end`, `map a x expr` | Visit JSON array elements. Mapping to a scalar produces a typed list. Mapping to JSON produces an array. |

`get` and `set` make independent copies. To change a child, edit the copy and put it back into its parent. JSON arrays and objects have a combined nesting limit of 32 levels. Copies count against the item and text budgets.

### Data files

File access starts disabled. Supply `--fs-read DIR` for read-only access or `--fs DIR` for reads and writes **before** `run`, `test`, `batch`, `request` or `serve`, or before the input of a compiled executable. A Rust host can call `program.run_with_files(&input, Some(path))` for read/write access. For read-only access, set `access.option("--fs-read", path_str)?` on a default `Access` and call `program.run_with_access(&input, &access)?`. Host commands for reading source code and cases work independently of this setting.

| Form | Behavior |
| --- | --- |
| `exists path` | Check whether a data file exists. |
| `read path`, `load path` | Read UTF-8 text or a JSON document. |
| `write path text`, `append path text` | Replace or append UTF-8 text. Both can create a file. |
| `save path value` | Write a value as compact JSON. |

Choose a **dedicated trusted directory**. A program can read and replace files there. Use simple filenames up to 128 ASCII letters, digits, underscores, hyphens and dots. Leading or trailing dots, device names, subdirectories, symbolic links and Windows reparse points are rejected. The host directory must already exist. Keep it under your control during a run. These checks do not provide OS isolation from another process changing files concurrently. Each run permits 256 file operations and up to 1 MiB per file. Replacements are staged before renaming. Successful writes persist if a later instruction fails. Cases and batch rows share the directory.

### Reusable libraries

Use `--lib NAME=DIR` once per library. Each `.ai` file exports its named functions or one function named after the file. For example, `call stats.mean xs` calls `mean.ai` in the directory bound to `stats`. Inside a library, unqualified calls refer to siblings, so the same library works under different names. Every library is local and explicit. Libraries can call other linked libraries by qualified name. Only reachable functions are included in a native executable.

```powershell
.\aicode.exe --lib stats=libraries/stats api examples/analytics stats.
.\aicode.exe --lib stats=libraries/stats test examples/analytics::summarize examples/analytics/summary.cases.json
.\aicode.exe --lib stats=libraries/stats build examples/analytics out/analytics
```

In Rust, use a source map with entries like `"main"` and `"stats.mean"` for `Project::compile`.

### Typed dictionaries and lists

The [checkout example](examples/checkout.ai) reads a price dictionary and a list of product codes. It looks up each price and adds the results in a single loop.

```text
dict:float prices strs cart
return sum map cart k get prices k
```

```powershell
.\aicode.exe run examples/checkout.ai '{"prices":{"tea":1.25,"milk":2.5},"cart":["tea","milk","tea"]}'
.\aicode.exe test examples/frequency.ai examples/frequency.cases.json
.\aicode.exe test examples/summary.ai examples/summary.cases.json
```

The checkout returns `5.0`. [Frequency](examples/frequency.ai) counts words with a typed dictionary. [Summary](examples/summary.ai) returns a mixed dictionary containing the number of items, the mean and a boolean. See [the v0.4 measurements](benchmarks/v04/README.md) for token counts and a timed coding trial.

AICode can produce a **standalone native executable** from a checked function or project. It generates Rust loops, branches and function calls, then builds them with Cargo. The program keeps the interpreter's arithmetic checks, source locations and per-run limits.

The optional [cloud coordinator](team/README.md) runs independent tasks for Nemotron and Kimi through the Windows Claude + Free AI API launcher. Try `.\team.ps1 -Demo` for an offline run with prewritten inputs. Neither the demo nor the coordinator uses MiMo. The release executable still runs independently of the launcher.

## Build your own executable

To validate dictionary and float handling in a native program, build checkout in a fresh directory. The optional Python check compares both backends with 1,000 fixed-seed reference results.

```powershell
.\aicode.exe build examples/checkout.ai out/checkout
python -I -B benchmarks/v04/checkout_check.py out/checkout/program.exe
```

The [rolling sum example](examples/rolling.ai) computes each window's sum in a single pass. The Windows package includes `rolling.exe` so you can try it immediately. Run `python benchmarks/native_check.py` for an optional comparison against 1,000 independent calculations. To build your own copy, choose a fresh destination directory. Both commands that generate files refuse to overwrite existing directories.

```powershell
.\aicode.exe test examples/rolling.ai examples/rolling.cases.json
.\aicode.exe build examples/rolling.ai out/rolling
.\out\rolling\program.exe '{"xs":[4,-1,3,0,6],"width":3}'
```

The result is `{"ok":true,"result":[6,2,9]}`. Copy just `program.exe` to run it on another compatible Windows x64 machine. It needs neither the AICode source files nor Rust at runtime. With no command-line argument it reads one JSON input per line, prints one response per line and continues after failed requests.

```powershell
'{"xs":[3,2,1],"width":2}','{"xs":[7],"width":1}' | .\out\rolling\program.exe
```

To inspect the Rust without building it, run `.\aicode.exe export examples/scores out/scores`. The generated Cargo package includes `src/generated.rs` for the selected entry point and all reachable functions. Both `build` and `export` accept compact source, JSON instruction arrays in a program object, project directories, `DIR::NAME` entries and standard input.

Building requires a recent Rust toolchain with edition 2024 support, a C compiler for bundled SQLite and ring, a working linker and the locked dependencies in the local Cargo cache. Run `cargo fetch --locked` on the build machine to populate that cache. The `build` command uses Cargo offline. On Windows it can find the rustup installation in the user profile and prefers the installed stable x64 GNU toolchain if no toolchain environment override is set. If dependencies are missing, the exported project remains available. On a networked build machine run `cargo build --release --locked` in that folder. Cargo places the resulting binary under `target/release/aicode-native` with the host platform's executable extension.

Native generation currently accepts up to 64 nested control-flow blocks. Generated code uses numbered registers. Edit the original AICode files and rebuild into a new directory when you change a program.

## Earlier features

Version 0.2 adds text processing, conditional expressions, short-circuit list queries and `break`. The CLI can focus on one function in a project and test expected errors. The compact parser reserves the new keywords. Rename older variables such as `count`, `text` or `lower` if they conflict.

Try the [scores project](examples/scores) to turn a name and a list of numbers into a short report.

```powershell
.\aicode.exe run examples/scores '{"name":" Mia ","scores":[73,91,42],"pass":70}'
.\aicode.exe context examples/scores report
.\aicode.exe run examples/scores::report '{"scores":[73,91,42],"pass":70}'
.\aicode.exe test examples/scores examples/scores/cases.json
```

The project returns `"MIA: 2/3 passed"`. The report function alone returns `"2/3 passed"`. With no scores it returns `"no scores"`.

## Try it

Run these commands in PowerShell from this folder. The included Windows x64 executable runs without Python, a Rust installation, or a model API.

```powershell
.\aicode.exe run examples/positive.ai '{"xs":[-4,1,2,3]}'
.\aicode.exe test examples/positive.ai examples/positive.cases.json
```

The first command returns `{"ok":true,"result":6}`. The entire program is 11 tokens with both measured tokenizers.

```text
ints xs return sum filter xs x gt x 0
```

Read expressions from the operator outward. `gt x 0` tests whether an item is positive. `filter xs x gt x 0` keeps those items. `sum` adds them. The compiler combines these steps into one loop.

To write a program directly in the shell, use `-` for source read from standard input.

```powershell
'int n return mul n n' | .\aicode.exe run - '{"n":7}'
```

## Keep a larger project out of the prompt

The default guide is 201 tokens on both measured encodings. Add `guide data`, `guide files`, `guide net`, `guide sql`, `guide pkg`, `guide edit`, `guide project`, `guide types` or `guide classes` only for relevant features. `guide all` combines the compact guides. `guide json` documents the instruction-array format.

Use `api DIR PREFIX` to list matching signatures. `focus DIR NAME...` emits each selected function once and shares direct dependency signatures across the selection. It omits callers. Use `context` when you need caller names.

```powershell
.\aicode.exe focus examples/order discount shipping
@(
  '{"focus":["shipping","discount"]}'
  '{"body":{"shipping":"return if lt due 6000 399 0"},"run":"shipping","input":{"due":5000},"expect":399}'
  '{"run":"main","input":{"prices":[5000],"percent":0},"expect":5399}'
) | .\aicode.exe session examples/order
```

A session reads one JSON object per line. Keep the process open for repeated edits. Use `body` for an existing function with unchanged inputs or `edit` for complete source, including headers. Both take an object mapping function names to code. Multiple changes in a request are checked together. Add `run`, `input` and optionally `expect` to verify the candidate. The response reports the number of rebuilt functions. Only changed functions and their transitive callers need recompilation.

A compile error, runtime failure or mismatched expectation leaves the previous project active. Later requests still run. The process exits nonzero if any request failed. You can also send `{"api":"stats."}` or `{"focus":["main"]}`. Session edits are **in memory only**. To keep an accepted change, save the complete function to its source file. Sessions disable program file access so failed trials cannot change data files.

### Editing a single function

Use [PROMPT.md](PROMPT.md) or `aicode guide` as reusable instructions. For example, to change the free-shipping threshold, ask for the context of the shipping rule.

```powershell
.\aicode.exe context examples/order shipping
```

The command prints the packed source, signatures of functions it directly calls and the names of its callers. Shipping has one caller and no dependencies.

```text
shipping.ai -> int
int due return if and gt due 0 lt due 5000 499 0
called by main
```

Ask the model to return just the replacement for [shipping.ai](examples/order/shipping.ai). Check the function in isolation and then test the entire project.

```powershell
.\aicode.exe test examples/order::shipping examples/order/shipping.cases.json
.\aicode.exe check examples/order
.\aicode.exe test examples/order examples/order/cases.json
.\aicode.exe run examples/order '{"prices":[3000,2000],"percent":10}'
```

The example uses integer cents. The discount rounds down to whole cents, then shipping costs 499 cents on a positive balance below 5000. The last command returns 4999. If a rule changes, check whether the expected results should change with it.

Use `api DIR` to list all signatures or `pack FILE` to remove comments and indentation from a single file. Packing preserves the text inside quoted strings and skips validation. `context` and `DIR::NAME` compile the whole project, so errors in other modules still appear. If a project is broken, `pack` can still show the file being repaired.

The project entry point is `main`, defined in a block or by a single-function file named `main.ai`. `call discount base percent` passes arguments in the order declared by `discount.ai`. Pass the directory to compile all functions together. The compiler rejects missing dependencies, argument type errors and recursive cycles with missing return annotations. Additional library directories are loaded only when explicitly linked.

## Compact language

Start with zero or more pairs of input types and names. End with one top-level `return`. Whitespace separates words. A `#` outside quotes starts a comment that runs to the end of the line. Use ASCII identifiers of 1 to 32 letters, digits or underscores, with a letter or underscore first. Keywords and the prefix `__` are reserved.

| Form | Meaning |
| --- | --- |
| `int n`, `float x`, `bool flag`, `str name` | Read-only inputs. Integers are signed 64-bit. Strings use double quotes with JSON escapes. |
| `add a b`, `sub a b`, `mul a b`, `div a b`, `mod a b` | Checked arithmetic. Division of two integers truncates toward zero. A float operand gives floating-point arithmetic. Remainder has the dividend's sign. |
| `min a b`, `max a b`, `lt a b`, `le a b`, `gt a b`, `ge a b` | Numeric operations and comparisons. |
| `eq a b`, `ne a b` | Compare two numbers, two booleans or two strings. Text comparisons are case-sensitive. |
| `and a b`, `or a b`, `not a` | Boolean logic. Both binary operands are evaluated. Use `if` to guard unsafe calculations. |
| `cat a b`, `text value` | Join two strings or convert a scalar to text. |
| `trim s`, `lower s`, `upper s` | Remove outer whitespace or change Unicode letter case. |
| `contains s part`, `starts s part`, `ends s part` | Test for a substring, prefix or suffix. |
| `len xs`, `get xs i` | Length counts list items, dictionary keys or Unicode scalar values. List indices start at zero. |
| `map xs x expr`, `filter xs x test` | Transform elements to scalars or keep items passing a boolean test. |
| `count xs x test`, `any xs x test`, `all xs x test` | Count matches or test whether any or all items match. The last two stop as soon as the answer is known. On empty lists these return 0, false and true respectively. |
| `zip xs ys x y expr` | Transform pairs of scalars. The two lists must have equal length. |
| `range n`, `sum xs`, `prod xs` | Integer range from 0 up to but excluding n, numeric sum and product. Empty reductions return 0 and 1 in the element type. |
| `set a expr` | Create or update a scalar of fixed type. A collection can be copied to a fresh name for editing. |
| `list ys`, `push ys expr` | Create an empty integer list or append a matching scalar to any local list. |
| `if test ... else ... end` | Choose a branch. The else branch is optional. |
| `return if test yes no` | An expression that yields one of two values of the same type. Both branches are checked. Only the selected branch runs. It also works inside other expressions. |
| `range i n ... end`, `each x xs ... end` | Repeat with a read-only index or list element. The count is fixed at entry. |
| `break` | Exit the innermost loop. |
| `assert test`, `return expr` | Require a true condition or return a single value of any supported type. |

### Numbers and collections

Use `2.0`, `-0.25` or `1e3` for a float. Binary64 has ordinary rounding error. Use integers in minor units for exact currency arithmetic. Division by zero, non-finite results and out-of-range conversions are errors. Mixed arithmetic and comparisons require an exactly representable integer. Use `real x` to explicitly allow rounding. Scalar types must match for assignments, call arguments and the two branches of an expression. JSON inputs declared as floats accept exactly representable signed integers too.

| Form | Meaning |
| --- | --- |
| `real x`, `sqrt x`, `abs x` | Convert to float, take the square root, or take an absolute value preserving type. |
| `floor x`, `ceil x`, `trunc x`, `round x` | Convert to int by rounding down, up, toward zero, or to nearest with ties away from zero. |
| `new a floats` | Create an empty list. Choose `ints`, `floats`, `bools` or `strs` for a list or input type. |
| `new d dict:int` | Create an empty string-keyed dictionary. Use `dict:int`, `dict:float`, `dict:bool`, `dict:str` or `dict` for mixed scalars. |
| `put d k v`, `del d k` | Insert or replace, or remove a key if present. Inputs are read-only. Use `set local d` to make an independent copy. |
| `has d k`, `get d k` | Check membership, or read a typed dictionary. Missing keys on `get` raise `missing_key`. |
| `lookup d k fallback` | Read any dictionary. The fallback is evaluated eagerly and sets the expected type. Missing keys return the fallback. A present value of another type raises `type`. |
| `keys d`, `values d` | Produce a list of keys in ascending string order, or corresponding values for a typed dictionary. |

Typed lists and dictionaries contain scalars. For nested collections, use a JSON object or array. Use JSON arrays for lists and objects for dictionaries. Keys in compact source are expressions, so quote literals as in `put d "name" "Ada"`. A mixed dictionary distinguishes `1` from `1.0`. Case expectations in `test` use exact JSON equality, including that distinction.

New variables in a loop or branch are local. Initialize an accumulator before the block to keep it afterward. For example, this function sums the first `n` squares starting at zero.

```text
int n
set total 0
range i n
  set total add total mul i i
end
return total
```

The [JSON instruction format](GUIDE.md) is an alternative for generators with constrained output. Run `aicode schema` for its draft 2020-12 schema. It covers single-function instruction arrays. A plain JSON string inside an instruction refers to a variable. Use `{"str":"a literal"}` for literal text, as in [tag.json](examples/tag.json). Runtime input strings are ordinary JSON. Compact expressions and multi-file calls use the text front end. Both use the same typed bytecode executor.

## Validate, retry and reuse

- `check` compiles and type-checks every branch. Run `test` with a nonempty JSON array of cases. Each case has an input object and either an expected value or an expected error code. For example, `{"input":{"n":-1},"error":"negative_range"}` checks that the factorial program rejects negative inputs. The first failure reports a zero-based case number.
- `run` accepts a JSON input object, `@path` to load one from a file, or `-` to read it from stdin. The default is `{}`. Duplicate JSON keys, missing inputs, unexpected inputs, overflow and out-of-bounds access produce errors.
- Errors include `code`, `path` and `message`. For example, `subtotal.ai:3:1` means line 3, word 1. Single-file source uses the label `source`. JSON errors use zero-based JSON Pointer paths. Give the failing line and error to the model for a targeted retry.
- `batch` compiles once, reads one JSON object per line from stdin, and flushes one response per line. An invalid line produces an error and later requests still run. The process exits nonzero if any request failed.
- Rust callers can use `Program::compile(source)?` once and call `program.run_json(input)?` repeatedly. `Project::compile(&files)?` accepts a map of file stems to source strings.

```powershell
'{"xs":[1,2]}','{"xs":[-1,5]}' | .\aicode.exe batch examples/positive.ai
```

Limits include 1 MiB per source project or JSON document, 1,024 functions including library functions, 64 inputs per function, 4096 lowered instructions per function, and depth 32 for expressions and calls. A run has a shared budget of 1,000,000 execution steps and 100,000 collection items including inputs, appends, dictionary insertions, snapshots and copies. Removing a key does not refund the budget. Text operations have an 8 MiB cumulative budget for UTF-8 input, scanned operands, dictionary keys, string insertions and generated strings. Calls also charge for their working storage. These limits bound individual runs. Set host-level resource limits before exposing a service to untrusted traffic.

## Measurements

On a generated 333-function project, requesting four functions with `focus` took 107 tokens versus 179 with four separate contexts. The median time from a prepared edit to a verified result was 0.75 ms in a running session and 33.29 ms when saving the edit and launching a fresh process. In a separate authoring trial, six body edits took 89 source tokens versus 125 for complete functions. See the [v0.5 measurements and limitations](benchmarks/v05/README.md).

In a separate [v0.4 coding trial](benchmarks/v04/README.md), six new AICode solutions used 118 source tokens compared with 134 in Python on both tokenizers. Writing and checking them took 17.50 seconds and 17.99 seconds respectively. All 48 results passed. These small samples show a source token saving, with too little evidence for a general claim about coding speed.

### Five original examples

[The token script](benchmarks/tokens.py) counts source text with tiktoken 0.14.0. It removes final newlines and sums each file separately. The Rust and Python baselines use concise named functions. AICode uses filenames for function names. These five tasks use built-in list operations and were used to design the language. They are illustrative, with no claim of a typical saving on other tasks.

| Five examples combined | o200k_base | cl100k_base |
| --- | ---: | ---: |
| AICode as saved | 75 | 75 |
| AICode after pack | 73 | 73 |
| Compact Rust | 170 | 166 |
| Compact Python | 104 | 104 |
| AICode guide alone | 201 | 201 |

On `o200k_base` the packed source used 57% fewer tokens than Rust and 30% fewer than Python. The separate counts for the guide and the five packed examples add up to 274 tokens before any task instructions. Reuse the guide where possible. Actual input and output costs also depend on model tokenization, caching, tool calls and retries.

Both tokenizers measured the same counts for these project examples. Whole projects are packed one file at a time and joined with newlines. Focused context includes the target file and return type, packed body, direct dependency signatures and caller names.

| Edit target | Full packed project | Focused context |
| --- | ---: | ---: |
| Order shipping rule | 78 | 27 |
| Scores report | 103 | 44 |
| Scores display name | 103 | 25 |

### Execution time

The Windows 0.4 release build took 12.2 microseconds per run to sum positive values in a list of 1,000 integers on this machine. Version 0.3 took 11.7 microseconds. These are medians of five alternating measurements per build. The benchmark times repeated execution including argument validation on parsed input. It excludes process startup, compilation, JSON parsing and printing. It measures this interpreter, with no comparison to native Rust execution.

```powershell
$data = @{ xs = (1..1000) } | ConvertTo-Json -Compress
.\aicode.exe bench examples/positive.ai $data
```

## Build and verify

On this Windows machine, `.\build.ps1 -Test` uses the installed Rust GNU toolchain, runs tests, and places `aicode.exe` here. Other systems with Rust and a working linker can run the following commands.

```sh
cargo test --locked
cargo build --release --locked
cargo clippy --all-targets --locked -- -D warnings
```

The tests include 425 comparisons with [Rust functions](benchmarks/reference.rs) on valid inputs. [Native parity tests](tests/native.rs) also build generated Rust in a separate offline Cargo project and compare values, errors and source locations with the interpreter. For the optional token benchmark, install `tiktoken` in a Python environment and run `python benchmarks/tokens.py` after building. Its first run may download tokenizer dictionaries. The language executable runs without Python. Network operations require an explicit host grant.
