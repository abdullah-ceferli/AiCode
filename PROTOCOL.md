# AICode version 1 contract

Use `aicode info` to identify the installed compiler. Read `result.protocol` for the host interface and `result.version` for the release. Versions 1.0.0 through 1.5.0 report protocol 1. Version 1.1 adds a `features` array containing `function_blocks`, `typed_recursion` and `constants`. Older installations may omit it.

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
