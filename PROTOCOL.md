# AICode protocol 1 contract

Use `aicode info` to identify the installed compiler. Read `result.protocol` for the host interface and `result.version` for the release. Versions 1.0.0 through 2.0.0 report protocol 1. Version 1.1 adds a `features` array containing `function_blocks`, `typed_recursion` and `constants`. Older installations may omit it.

## Changes in 2.0

The host interface remains protocol 1. Feature flags include `web_routes`, `http_server`, `middleware` and `request_transactions`. Project selection supports `--locked`, `--env`, `--registry` and temporary libraries under the same rules as `run`. Only `serve` and `request` execute handlers. Both honor host access flags.

| Command | Result |
| --- | --- |
| `routes DIR` | Validate all entry points and return an array of `{method,path,chain}` records. |
| `request DIR METHOD TARGET [BODY]` | Dispatch without HTTP. BODY is JSON, `@file` or `-`, and headers are empty. The CLI wraps `{status,body}` in `ok/result`. Status 405 includes an `allow` list. HTTP errors are completed responses, while execution failures use CLI errors. |
| `serve DIR [PORT]` | Bind IPv4 loopback, default 8080. Port 0 selects a free port. The first stdout line is `{"ok":true,"url":"http://127.0.0.1:PORT","port":PORT}` with the actual numeric port substituted. HTTP responses contain just the body. Execution failures return a generic 500. |

A project has a `routes.json` object with a required `routes` map and optional `middleware` array. Keys are an uppercase method, one space and a path. Methods are GET, POST, PUT, PATCH and DELETE. A route names a function or a nonempty list ending with a handler. Global middleware precedes per-route middleware. At most eight middleware functions can run per route. Every function accepts no inputs or a single `json req`. Each step has its own VM execution limits. SQL statements count against a shared request budget.

| Request field | Meaning |
| --- | --- |
| `method`, `path` | Method and decoded absolute path without the query. |
| `params`, `query` | String maps. Decode percent escapes once. A plus represents a space only in query fields. Duplicate query keys fail. |
| `body` | Parsed JSON, or null if absent. GET rejects bodies. |
| `headers` | Lowercase header names with string values. The HTTP server removes Cookie. |
| `context` | Initially an empty object. Middleware may replace it with a JSON value. |

Routes match case-sensitive literals made of ASCII letters, digits, `-._~` and named `:param` segments. Names must be unique along a path. A literal wins at the first differing segment, then the method is selected. Equal shapes for the same method fail at startup. There is no trailing slash normalization. Unmatched paths return 404 and unsupported methods on matching paths return 405. Reject malformed escapes, dot segments, empty segments, encoded path separators and control characters.

Middleware accepts `true` to continue and `false` to end with 403. A single `next` field replaces context. Any step may end with an object containing exactly `status` (integer 200–599) and `body`. These two keys together are reserved. Status 204, 205 and 304 require null and omit the HTTP body. Other handler values become 200 responses. The host commits the request's SQL transaction only after a valid response below 400. Use transactional tables with MySQL and avoid statements that implicitly commit. File and network effects are independent.

The development server handles one request per connection. It accepts HTTP/1.1 from loopback with Host set to `127.0.0.1` or `localhost` and the listening port. Nonempty bodies require Content-Length and `application/json`. The server rejects duplicate headers, transfer or content encoding, foreign origins and cross-site browser requests. Limits include 256 routes, 32 segments, 128 query fields, an 8 KiB target, 64 headers within a 16 KiB request head, a five-second request read deadline and 1 MiB each for the request and response bodies.

## Changes in 1.9

Flags are `local_registry`, `package_publish` and `auto_install`. A caller passes `--registry DIR` for a local registry. `publish DIR NAME` writes an immutable release and returns the name, version, digest, source filenames and bundled aliases. `search [PREFIX]` returns a `packages` object mapping each name to a numerically descending array of versions. Only numeric three-part versions are supported.

`reg:NAME[@VERSION]` selects a version using an exact number, `latest` or a caret requirement. `add` and `update` resolve versions. `install` and automatic restore always require the pinned version and SHA-256. Supplying a registry allows a missing registry snapshot to be restored during project loading. A damaged cache requires explicit install. Normal compilation never opens upstream local source paths from the manifest. Errors include `registry`, `version_missing`, `version_exists` and `package_changed`.

## Changes in 1.8

Flags are `project_environments` and `dependency_lock`. `env DIR NAME` creates a named copy of the selected dependency environment. `env DIR` returns `directory`, `environment` (null for default), `locked`, `dependencies` and `libraries`. Use `--env NAME` before a command to select an environment without changing the source root.

`aicode.lock` format 1 stores `dependencies` with the exact direct pins and `libraries` with hashes for all linked aliases. A present lock is checked automatically. `--locked` also rejects a missing lock and forbids changes to pins. The command `lock DIR` rebuilds a lock from verified installed data. Errors include `environment`, `lock_missing`, `lock_mismatch` and `locked`. Legacy projects without a lock can still run.

## Changes in 1.7

Feature flags are `async_functions`, `spawn` and `await`. In compact source, use `async fn` or `private async fn` for standalone functions. The public signature is prefixed with `async ` and `describe` adds `"async":true` for these entries. A host invoking an async entry point gets one completed result. Host requests, JSON lines and sessions retain the same reply format.

The compact compiler links `spawn name call fnName args` and `await name`. An inline `await call fnName args` runs on the current thread. Handles are local, single-use and cannot cross a branch or loop. A protected await must be the first operation in its try block. Failures surface at await with the worker’s original location. The static audit includes operations reachable through tasks. `limits.tasks` is eight per run. A worker uses a bounded part of the parent budget and can read granted files and use authorized network destinations. It has no database, file-write or nested spawn capability. Error codes include `async`, `await`, `task_limit`, `task_start` and `task_failed`.

## Changes in 1.6

Feature flags are `try_catch`, `throw` and `optional_values`. JSON instruction forms include `["try"]`, `["catch","err"]`, `["end"]` and `["throw",{"str":"message"}]`. The handler binds an error object with the usual `code`, `path` and `message`. A thrown message has code `thrown`. A caught error yields a normal successful reply if the function subsequently succeeds. Only recoverable runtime failures enter the handler. Resource limits, denied permissions and database errors abort execution. Neither branch rolls back prior effects.

`["none","dst"]` produces JSON null. `["some","dst",value]` converts a value to JSON. `["present","dst","value"]` tests a JSON value for non-null. `["unwrap","dst","int","value"]` checks for null before converting to the requested type. Null produces error code `none`. The host still supplies all declared arguments, including a JSON null when an optional value is absent.

## Changes in 1.5

The feature flags are `traits`, `interfaces`, `generic_functions` and `visibility`. The optional `traits` object in `describe` maps a visible contract name to its methods. Each method has an ordered `args` array of type names excluding `self` and a `result` type name. Both contract keywords use this representation. Class fields retain their JSON representation regardless of visibility.

The public `api` lists generic signatures once, including any bounds. It omits private functions, private methods and generated specializations. A private function cannot be selected as the entry point. Private helpers remain available to the defining file and private members to the owning implementation. Field visibility is enforced on typed source expressions. Reading or serializing raw JSON can still expose those fields.

Supply explicit types with `call name<T,U>`. A template requires a declared result type. New type combinations requested by edited callers are compiled with the candidate program. If a checked edit fails, the live program remains unchanged. Edit generic definitions and contracts in their source files and reload the project. Error codes include `trait`, `generic` and `private`. Protocol version 1 and the default prompt remain unchanged.

## Changes in 1.4

The new feature flags are `classes`, `methods`, `constructors` and `shared_types`. The `types` map in `describe` includes imported definitions. A class uses the `class` key with ordered field pairs, following the same representation as a struct. Instances are JSON objects. File names in `use` are identifiers without a path or extension. The compiler resolves them from the supplied project sources.

Custom constructors and methods appear in `api` as `Type.new` and `Type.method`. Instance signatures begin with a typed `self`. Calling a method as an entry point, for example `examples/cart::Item.total`, requires a JSON argument named `self`. Source and body edits omit this implicit parameter. A default constructor is generated at its use site, so it has no separate API entry. Errors may include `import`, `import_cycle`, `impl`, `constructor` and `method`.

## Changes in 1.2 and 1.3

The `native_scalar_loops` feature indicates optimization of eligible native entry points. There are no new host arguments for this feature.

Version 1.3 adds `structs`, `enums` and `type_aliases`. In compact files, `check`, `api` and `describe` can show declared names. If the entry file declares types, `describe` includes a `types` object keyed by name. Each definition has one field, either `alias` with the built-in type name, `enum` with an array of string variants, or `struct` with ordered pairs of field name and type name. Values travel as ordinary JSON. The Rust API exposes the declared result via `result_name()` and its storage type via `output_type()`. Errors can include `declaration`, `struct`, `field` and `variant`.

## Changes in 1.1

Compact source now accepts `fn NAME ... end` blocks, `-> TYPE` return declarations and `const`. Inside a session, use the declared function name without its filename. The `source` response is the editable function content, excluding the outer `fn` and `end` and shared file constants. Use `focus` to include shared literals. A body edit retains the typed return declaration.

Recursive calls are checked against explicit signatures. A missing signature in a recursive cycle produces `cycle`, and a declared return type mismatch produces `return_type`. The maximum active call depth includes the entry function. Exceeding it returns `call_depth` in both backends. The static audit visits each reachable function once, including recursive functions.

## Compatibility policy

The 1.x line aims to keep documented compact language syntax and semantics, JSON instructions, command forms, case files, package manifests and the protocol 1 fields below compatible. Additional fields, commands, operations and error codes may appear. A deliberate incompatible change to this interface calls for a new major version. Correctness and safety fixes may reject ambiguous or invalid input that an earlier version accepted.

Hosts should ignore extra response fields. Use error codes for branching and paths for locating problems. Diagnostic prose, exact timings, prompt wording, optimization choices, Rust implementation details and generated source layout can change. Treat package versions as independent of the compiler version. The bundled standard library pins still use 0.7.0.

## Data and program interface

Inputs are UTF-8 JSON objects. Supply exactly the named arguments. Duplicate keys are rejected. The 14 built-in types and execution limits come from `info`. For example, integers use signed 64-bit arithmetic, floats are finite binary64 values, and each run has a fresh execution budget. The defaults include 1 MiB per source document or input line and 1,000,000 steps per run. Read the actual limits from the installed compiler.

- `describe SOURCE` returns `result.inputs` (a map of names to type names), `result.output` and `result.audit`. The order of keys in a JSON object has no meaning. Compact `call` expressions use declaration order, available through `api DIR`.
- `audit SOURCE` returns `result.functions` and `result.operations`. Counts refer to reachable instruction sites, including conditional branches. The audit does not establish whether a particular execution is safe.
- `run SOURCE [INPUT]` and each line of `batch SOURCE` return `{"ok":true,"result":VALUE}` on success. The result can be null. Native executables accept a JSON argument or one JSON object per line on stdin.
- `check SOURCE` returns `{"ok":true,"output":"int"}` for an integer program. `test` and `selftest` report a top-level `passed` count. The source schema comes directly from `schema`. Commands such as `api`, `brief`, `guide` and `--version` intentionally print text.
- Ordinary failures return `{"ok":false,"error":{"code":"...","path":"...","message":"..."}}`. A failing standalone test instead reports `ok:false`, the zero-based `case`, `expected` and an `actual` run response. Invalid test documents produce ordinary errors.

## Tests and sessions

A suite is a nonempty array. Every case needs an object named `input` and either `expect` or an `error` code.

```json
[
  {"input":{"due":1},"expect":499},
  {"input":{"due":0},"expect":0},
  {"input":{"due":"1"},"error":"input_type"}
]
```

The runner validates the case structure before execution. Standalone tests stop on the first mismatch. A granted file write, network request or database transaction from an earlier case may persist. Use disposable data for integration tests.

Session requests and replies are UTF-8 JSON lines. The process replies and flushes once per line. A failed request does not prevent subsequent requests. The final exit status is zero for success and nonzero if any request failed.

1. Open `session DIR --test` for the default suite or `session DIR CASES` for a specific file. Use `DIR::NAME` to test a function other than main. The host supplies these paths at startup. A plain session has no suite.
2. Read signatures with `{"api":""}`, inspect a function with `{"describe":"main"}`, or request its accepted source with `{"source":"main"}`.
3. Submit one edit kind per request. `edit` supplies full functions, `body` retains existing parameters, `patch` replaces a unique word sequence and `fix` attempts a limited repair. Each request may include a `run` with optional `input` and `expect`.
4. AICode compiles the staged changes and affected callers, checks any explicit run, then runs the loaded suite against the chosen target. Successful responses include `result.rebuilt`, a `result.value` for an explicit run, and `result.passed` when a suite was active. A mismatch returns `case_mismatch` with a path such as `/cases/1`. A failing edit leaves the previous project intact.
5. Send `{"test":true}` to check the current code. A suite can initially fail so the session can repair it. Session requests cannot replace or disable the suite. Restart to pick up disk changes. A session never saves its edits or grants program I/O.

The [checked order example](examples/order/checked.jsonl) and [integration tests](tests/v10.rs) demonstrate these behaviors.
