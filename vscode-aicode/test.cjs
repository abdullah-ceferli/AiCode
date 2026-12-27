// Set NODE_PATH to a directory containing vscode-textmate and vscode-oniguruma.
const fs = require("node:fs");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const assert = require("node:assert/strict");
const tm = require("vscode-textmate");
const onig = require("vscode-oniguruma");
const root = path.resolve(__dirname, "..");
const extension = path.resolve(process.argv[2] || __dirname);
const read = name => fs.readFileSync(path.join(extension, name), "utf8");
const {languages, grammars, snippets} = JSON.parse(read("package.json")).contributes;
const exe = path.join(root, process.platform === "win32" ? "aicode.exe" : "aicode");

async function verify() {
  assert.ok(languages[0].extensions.includes(".ai"));
  assert.equal(languages[0].id, grammars[0].language);
  const config = JSON.parse(read(languages[0].configuration));
  const inc = new RegExp(config.indentationRules.increaseIndentPattern);
  assert.ok(inc.test("  each row rows") && !inc.test("return if yes 1 0"));
  await onig.loadWASM(fs.readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm")));
  const registry = new tm.Registry({
    onigLib: Promise.resolve({
      createOnigScanner: regexes => new onig.OnigScanner(regexes),
      createOnigString: str => new onig.OnigString(str),
    }),
    loadGrammar: async () => tm.parseRawGrammar(read(grammars[0].path), grammars[0].path)
  });
  const grammar = await registry.loadGrammar("source.aicode");
  const tokens = (line, state = tm.INITIAL) => grammar.tokenizeLine(line, state);
  const scope = (line, text) => {
    const index = line.indexOf(text);
    assert.notEqual(index, -1);
    return tokens(line).tokens.find(t => t.startIndex <= index && index < t.endIndex).scopes.at(-1);
  };
  for (const [line, word, kind] of [
    ["try", "try", "keyword.control"],
    ["catch err", "catch", "keyword.control"],
    ["throw msg", "throw", "keyword.control"],
    ["async fn cost", "async", "storage.modifier"],
    ["spawn t call cost", "spawn", "keyword.control"],
    ["return await t", "await", "keyword.control"],
    ["unwrap int some 1", "unwrap", "support.function.builtin"],
    ["trait Priced", "trait", "storage.type"],
    ["interface Named", "Named", "entity.name.type"],
    ["impl Priced for Item", "for", "keyword.control"],
    ["private fn helper", "private", "storage.modifier"],
    ["class A public int x end", "public", "storage.modifier"],
    ["fn price<T:Priced>", "<T:Priced>", "storage.type.generic"],
    ["call id<int> 1", "<int>", "storage.type.generic"],
    ["class User str name end", "class", "storage.type"],
    ["impl User", "User", "entity.name.type"],
    ["use models", "use", "keyword.control.import"],
    ["use models", "models", "entity.name.namespace"],
    ["return self.name", "self", "variable.language"],
    ["return u.greet", "u.", "variable.other.readwrite"],
    ["return Item.new 15", "new", "entity.name.function"],
    ["type Id int", "Id", "entity.name.type"],
    ["enum State Ready Sent end", "enum", "storage.type"],
    ["struct Point int x end", "Point", "entity.name.type"],
    ["make Point 1 2", "make", "storage.type"],
    ["return Parcel.weight p", "weight", "variable.other.property"],
    ["State.Ready", "State", "entity.name.type"],
    ["fn power int n -> int", "fn", "storage.type.function"],
    ["fn power int n -> int", "power", "entity.name.function"],
    ["int n -> int", "->", "keyword.operator.return-type"],
    ["const LIMIT 4", "LIMIT", "variable.other.constant"],
    ["dict:float prices", "dict:float", "storage.type"], ["return true", "true", "constant.language.boolean"],
    ["set x -3.5e-2", "-3.5e-2", "constant.numeric"], ["call stats.mean xs", "stats.mean", "entity.name.function"],
    ['return "a#b\\"x" # hello', "#b", "string.quoted.double"], ['return "a#b\\"x" # hello', "# hello", "comment.line.number-sign"],
    ["return query sql []", "[]", "constant.language.empty-array"], ["set target 0", "target", "variable.other.readwrite"],
    ["return http url options", "http", "support.function.io"], ["return if b 1 0", "if", "keyword.control"],
  ]) assert.equal(scope(line, word), kind + ".aicode", line);
  const ops = fs.readFileSync(path.join(root, "src/language.rs"), "utf8").split("const OPS:")[1].split("];")[0];
  const names = [...ops.matchAll(/\("([a-z]+)",/g)].map(match => match[1]);
  assert.ok(names.length >= 60);
  for (const op of names) assert.match(scope(op, op), /^(support|storage|keyword)\./, op);
  let count = 0;
  for (const dir of ["examples", "libraries"]) {
    const base = path.join(root, dir);
    for (const file of fs.readdirSync(base, {recursive: true}).filter(f => f.endsWith(".ai"))) {
      let state = tm.INITIAL;
      for (const line of fs.readFileSync(path.join(base, file), "utf8").split(/\r?\n/)) {
        const result = tokens(line, state);
        for (const t of result.tokens) {
          if (line.slice(t.startIndex, t.endIndex).trim()) assert.ok(t.scopes.length > 1, file + ": " + line);
        }
        state = result.ruleStack;
      }
      count++;
    }
  }
  const fixtures = {
    try: ["int n", "return value"],
    optional: ["json data", ""],
    async: ["", "fn main return await call square 7 end"],
    spawn: ["async fn square int n -> int return mul n n end fn main", "return answer end"],
    trait: ["", "fn main return 1 end"],
    interface: ["", "fn main return 1 end"],
    generic: ["", "fn main return call id<int> 7 end"],
    class: ["", 'fn main return User.new "Ada" end'],
    impl: ["class User str name end", "fn main User u return u.greet end"],
    ctor: ["class Item int price end impl Item", "end fn main return Item.new 5 end"],
    type: ["", "fn main Id i return i end"], enum: ["", "fn main return State.Ready end"],
    struct: ["", "fn main Point p return Point.x p end"], make: ["struct Point int x int y end fn main return", "end"],
    fn: ["", ""], const: ["", "return LIMIT"], each: ["ints items\nlist results", "return results"], fetch: ["str url", "return response"],
    if: ["bool condition", "return result"], object: ["", "return result"],
    map: ["ints items", ""], query: ["", ""]
  };
  assert.ok(inc.test("struct Point") && inc.test("enum State") && !inc.test("enum State A B end"));
  assert.ok(inc.test("impl Item") && inc.test("class Point") && !inc.test("class User str name end"));
  assert.ok(inc.test("fn main int n -> int"));
  assert.ok(inc.test("try") && inc.test("catch err") && inc.test("private async fn loadData"));
  assert.ok(inc.test("private fn helper") && inc.test("public fn id<T> T x -> T"));
  assert.ok(inc.test("trait Priced") && inc.test("interface Named"));
  const defs = Object.values(JSON.parse(read(snippets[0].path)));
  for (const {prefix, body} of defs) {
    const [header, footer] = fixtures[prefix];
    const defaults = {};
    const code = body.join("\n").replace(/\$\{(\d+):([^}]+)\}/g, (_, i, v) => defaults[i] = v)
      .replace(/\$(\d+)/g, (_, i) => defaults[i]);
    const input = [header, code, footer].join("\n");
    const result = execFileSync(exe, ["check", "-"], {input, encoding:"utf8"});
    assert.ok(JSON.parse(result).ok, input);
  }
  const standard = JSON.parse(read(snippets[1].path));
  const signatures = execFileSync(exe, ["std"], {encoding:"utf8"}).trim().split(/\r?\n/);
  assert.equal(signatures.length, Object.keys(standard).length);
  for (const line of signatures) {
    const [header, type] = line.split(" -> ");
    const [name, ...params] = header.split(" ");
    const group = name.split(".")[0];
    const snippet = standard["Call " + name];
    assert.equal(snippet.prefix, "std-" + name.replace(".", "-"));
    const expression = snippet.body.join("\n").replace(/\$\{\d+:([^}]+)\}/g, "$1");
    assert.equal(expression, "call " + name + " " + params.filter((_, i) => i % 2).join(" "));
    const input = params.join(" ") + "\nreturn " + expression;
    const result = execFileSync(exe, ["--lib", group + "=std:" + group, "check", "-"], {input, encoding:"utf8"});
    assert.equal(JSON.parse(result).output, type, name);
  }
  console.log(names.length + " operations, " + count + " files and " + (defs.length + signatures.length) + " snippets passed.");
}
verify().catch(err => { console.error(err); process.exitCode = 1; });
