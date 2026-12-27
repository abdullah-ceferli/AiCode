#[path = "support/packages.rs"]
mod support;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpStream},
    process::{Child, Stdio},
    time::Duration,
};
use support::Sandbox;

fn app(code: &str, routes: Value) -> Sandbox {
    let s = Sandbox::new();
    s.write("app/main.ai", code);
    s.write("app/routes.json", &routes.to_string());
    s
}
fn dispatch(s: &Sandbox, method: &str, path: &str) -> Value {
    s.ok(&["request", "app", method, path])["result"].clone()
}

#[test]
fn checked_entries_and_duplicate_patterns() {
    let s = app("int n return n", json!({"routes":{"GET /":"main"}}));
    s.error(&["routes", "app"], "web_route");
    s.write("app/main.ai", "return 1");
    for config in [
        json!({"routes":{}}),
        json!({"routes":{"GET /:name/:name":"main"}}),
        json!({"routes":{"GET /:a":"main","GET /:b":"main"}}),
        json!({"routes":{"get /":"main"}}),
        json!({"routes":{"GET /bad/../ok":"main"}}),
        json!({"routes":{"GET /":[]}}),
        json!({"routes":{"GET /":vec!["main";10]}}),
        json!({"routes":{"GET /":"main"},"middlewar":[]}),
    ] {
        s.write("app/routes.json", &config.to_string());
        s.error(&["routes", "app"], "web_route");
    }
    s.write(
        "app/routes.json",
        r#"{"routes":{"GET /":"main","GET /":"main"}}"#,
    );
    s.error(&["routes", "app"], "invalid_json");
    s.write("app/routes.json", r#"{"routes":{"GET /":"missing"}}"#);
    s.error(&["routes", "app"], "function");
}

#[test]
fn literal_routes_take_precedence_even_across_methods() {
    let s = app(
        "fn show json req return get req \"params\" end fn featured return 7 end",
        json!({"routes":{
            "GET /item/:id":"show","GET /item/top":"featured","DELETE /item/:id":"show"
        }}),
    );
    assert_eq!(dispatch(&s, "GET", "/item/top")["body"], 7);
    assert_eq!(dispatch(&s, "GET", "/item/99")["body"], json!({"id":"99"}));
    let denied = dispatch(&s, "DELETE", "/item/top");
    assert_eq!(denied["status"], 405);
    assert_eq!(denied["allow"], json!(["GET"]));
    assert_eq!(dispatch(&s, "GET", "/item")["status"], 404);
}

#[test]
fn unicode_query_strings_and_json_body() {
    let s = app(
        "json req return req",
        json!({"routes":{"POST /:city":"main"}}),
    );
    let reply = s.ok(&[
        "request",
        "app",
        "POST",
        "/Bak%C4%B1?q=one+two&code=a%2Bb&empty",
        r#"{"x":[1,true]}"#,
    ]);
    let body = &reply["result"]["body"];
    assert_eq!(body["path"], "/Bakı");
    assert_eq!(body["params"]["city"], "Bakı");
    assert_eq!(
        body["query"],
        json!({"q":"one two","code":"a+b","empty":""})
    );
    assert_eq!(body["body"], json!({"x":[1,true]}));
    assert_eq!(body["method"], "POST");
}
#[test]
fn reject_ambiguous_targets() {
    let s = app("return 7", json!({"routes":{"GET /:id":"main"}}));
    for path in [
        "/a%2Fb",
        "/a%5cb",
        "/a%0a",
        "/%2E.",
        "//x",
        "/x#z",
        "/x?k=1&%6b=2",
        "/x?=1",
        "/x?a=%ab",
        "/x?bad=%2",
        "/x/",
    ] {
        assert_eq!(dispatch(&s, "GET", path)["status"], 400, "{path}");
    }
    assert_eq!(
        s.ok(&["request", "app", "GET", "/test", "null"])["result"]["status"],
        400
    );
}

#[test]
fn ordered_global_and_route_middleware() {
    let s = app(
        r#"fn start
      new out object put out "next" 10 return out end
      fn allow json req return eq as int get req "context" 10 end
      fn deny return false end
      fn show json req return get req "context" end
      fn broken return 5 end"#,
        json!({"middleware":["start"],"routes":{
          "GET /":["allow","show"], "GET /no":["deny","broken"], "GET /broken":["broken","show"]}}),
    );
    assert_eq!(dispatch(&s, "GET", "/")["body"], 10);
    assert_eq!(dispatch(&s, "GET", "/no")["status"], 403);
    s.error(&["request", "app", "GET", "/broken"], "web_middleware");
    assert_eq!(
        s.ok(&["routes", "app"])["result"].as_array().unwrap().len(),
        3
    );
}

#[test]
fn sql_transaction_spans_the_chain_and_rejects_roll_back() {
    let s = app(
        r#"
      fn writeRow
        exec "CREATE TABLE IF NOT EXISTS items(n INTEGER)" []
        exec "INSERT INTO items VALUES (?)" 1
        return true
      end
      fn rows return query "SELECT COUNT(*) AS n FROM items" [] end
      fn reject return false end
      fn fail assert false return true end
      fn invalid return parse "{\"status\":204,\"body\":5}" end
      fn conflict return parse "{\"status\":409,\"body\":\"duplicate\"}" end
    "#,
        json!({"routes":{
        "POST /ok":["writeRow","rows"],"POST /reject":["writeRow","reject","rows"],
        "POST /conflict":["writeRow","conflict"],"POST /error":["writeRow","fail"],
        "POST /invalid":["writeRow","invalid"],"GET /count":"rows"}}),
    );
    let post =
        |path: &str| s.ok(&["--db", "data.db", "request", "app", "POST", path])["result"].clone();
    assert_eq!(post("/ok")["body"], json!([{"n":1}]));
    assert_eq!(post("/reject")["status"], 403);
    assert_eq!(post("/conflict")["status"], 409);
    s.error(
        &["--db", "data.db", "request", "app", "POST", "/error"],
        "assertion",
    );
    s.error(
        &["--db", "data.db", "request", "app", "POST", "/invalid"],
        "web_response",
    );
    assert_eq!(
        s.ok(&["--db-read", "data.db", "request", "app", "GET", "/count"])["result"]["body"],
        json!([{"n":1}])
    );
    s.error(
        &["--db-read", "data.db", "request", "app", "POST", "/ok"],
        "database_read_only",
    );
}

#[test]
fn web_supports_named_environments_and_lock_checks() {
    let s = app(
        "return call calc.total 3",
        json!({"routes":{"GET /":"main"}}),
    );
    s.write("lib/total.ai", "int n return mul n 4");
    s.ok(&["init", "app"]);
    s.ok(&["add", "app", "calc=../lib"]);
    s.ok(&["env", "app", "test"]);
    assert_eq!(
        s.json("app/aicode.lock"),
        s.json("app/.aicode/envs/test/aicode.lock")
    );
    assert_eq!(
        s.ok(&["--locked", "--env", "test", "request", "app", "GET", "/"])["result"]["body"],
        12
    );
    std::fs::remove_file(s.0.join("app/aicode.lock")).unwrap();
    s.error(&["--locked", "routes", "app"], "lock_missing");
    s.error(&["serve", "app", "65536"], "usage");
}

struct Server {
    child: Child,
    port: u16,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Server {
    fn start(s: &Sandbox) -> Self {
        let child = s
            .command(&["serve", "app", "0"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Self { child, port: 0 };
        let mut line = String::new();
        BufReader::new(server.child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let ready: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(ready["ok"], true, "{line}");
        server.port = ready["port"].as_u64().unwrap() as u16;
        assert_eq!(ready["url"], format!("http://127.0.0.1:{}", server.port));
        server
    }
    fn connect(&self) -> TcpStream {
        let s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        s
    }
    fn send(&self, request: &str) -> (u16, String, Value) {
        let mut socket = self.connect();
        socket
            .write_all(request.replace("{port}", &self.port.to_string()).as_bytes())
            .unwrap();
        socket.shutdown(Shutdown::Write).unwrap();
        let mut buf = String::new();
        socket.read_to_string(&mut buf).unwrap();
        let (head, body) = buf.split_once("\r\n\r\n").unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        assert!(
            head.contains("Connection: close") && head.contains("Content-Type: application/json")
        );
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        (status, head.to_owned(), serde_json::from_str(body).unwrap())
    }
    fn call(&self, line: &str, extra: &str) -> (u16, String, Value) {
        self.send(&format!(
            "{line} HTTP/1.1\r\nHost: 127.0.0.1:{{port}}\r\n{extra}"
        ))
    }
}
#[test]
fn http_json_headers_and_concurrent_connections() {
    let s = app(
        "json req return req",
        json!({"routes":{"POST /echo":"main","GET /":"main"}}),
    );
    let server = Server::start(&s);
    let mut pending = server.connect();
    pending.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    let (status,_,req)=server.call("POST /echo","Content-Type: application/json; charset=utf-8\r\nContent-Length: 7\r\nX-Test: yes\r\nCookie: private\r\nOrigin: http://127.0.0.1:{port}\r\n\r\n{\"n\":2}");
    assert_eq!(status, 200);
    assert_eq!(req["body"]["n"], 2);
    assert_eq!(req["headers"]["x-test"], "yes");
    assert!(req["headers"].get("cookie").is_none());
    let (status, head, _) = server.call("PUT /echo", "\r\n");
    assert_eq!(status, 405);
    assert!(head.contains("Allow: POST"));
    assert_eq!(server.call("GET /unknown", "\r\n").0, 404);
}

#[test]
fn http_rejects_bad_requests_and_recovers() {
    let s = app("return 1", json!({"routes":{"POST /":"main"}}));
    let server = Server::start(&s);
    for (extra, code) in [
        ("Origin: https://example.org\r\n\r\n", 403),
        ("Sec-Fetch-Site: cross-site\r\n\r\n", 403),
        ("Host: localhost\r\n\r\n", 400),
        ("Content-Length: 1\r\ncontent-length: 1\r\n\r\nx", 400),
        ("Content-Length: 1048577\r\n\r\n", 413),
        ("Transfer-Encoding: chunked\r\n\r\n", 400),
        ("Expect: 100-continue\r\n\r\n", 417),
        ("Content-Length: 2\r\n\r\n{}", 415),
        (
            "Content-Length: 2\r\nContent-Type: application/json\r\n\r\n{x",
            400,
        ),
        (
            "Content-Length: 13\r\nContent-Type: application/json\r\n\r\n{\"q\":1,\"q\":2}",
            400,
        ),
    ] {
        assert_eq!(server.call("POST /", extra).0, code, "{extra}")
    }
    assert_eq!(
        server.send("GET / HTTP/1.1\r\nHost: example.org\r\n\r\n").0,
        403
    );
    assert_eq!(
        server
            .send("POST / HTTP/1.1\nHost: 127.0.0.1:{port}\r\n\r\n")
            .0,
        400
    );
    assert_eq!(server.call("POST /", "\r\n").0, 200);
}
#[test]
fn http_keeps_diagnostics_out_of_error_responses() {
    let s = app(
        r#"fn broken throw "secret" return 1 end fn ready return true end"#,
        json!({"routes":{"GET /broken":"broken","GET /":"ready"}}),
    );
    let server = Server::start(&s);
    let (status, _, body) = server.call("GET /broken", "\r\n");
    assert_eq!(status, 500);
    assert!(!body.to_string().contains("secret"));
    assert_eq!(server.call("GET /", "\r\n").2, true);
}
