use aicode::{Access, Database, MAX_BYTES, Program, Project, Result};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::thread;
use std::time::Duration;

fn sqlite() -> Access {
    let mut access = Access::default();
    access.database = Some(Database::Sqlite(":memory:".into()));
    access
}
fn run(src: &str, inputs: Value, access: &Access) -> Result<Value> {
    Program::compile(src)?.run_with_access(&inputs, access)
}

#[test]
fn base_types_are_distinct_in_both_syntaxes() {
    for (name, v) in [
        ("int", json!(42)),
        ("str", json!("Ada")),
        ("float", json!(2.25)),
        ("bool", json!(true)),
    ] {
        for source in [
            format!("{name} x return x"),
            json!({"inputs":{"x":name},"code":[["return","x"]]}).to_string(),
        ] {
            let p = Program::compile(&source).unwrap();
            assert_eq!(p.output_type(), name);
            assert_eq!(p.run(&json!({"x":v})).unwrap(), v);
        }
    }
}

#[test]
fn sqlite_parameters_types_and_quoted_text() {
    let src = r#"json args
        exec "CREATE TABLE t (name TEXT,n INT,v REAL,b INT,empty TEXT)" []
        exec "INSERT INTO t VALUES (?,?,?,?,?)" args
        return query "SELECT * FROM t WHERE n > ?" 1"#;
    let name = "a' or 1=1 -- ☕";
    let result = run(src, json!({"args":[name,7,1.25,true,null]}), &sqlite()).unwrap();
    assert_eq!(
        result,
        json!([{"name":name,"n":7,"v":1.25,"b":1,"empty":null}])
    );
    let doc = json!({"inputs":{"args":"ints"},"code":[
        ["exec",{"str":"CREATE TABLE pair (a, b)"},"none"],
        ["exec",{"str":"INSERT INTO pair VALUES (?,?)"},"args"],
        ["query","rows",{"str":"SELECT a + b AS total FROM pair"},"none"],
        ["return","rows"]]} );
    let mut doc = doc;
    doc["code"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!(["new", "none", "array"]));
    assert_eq!(
        run(&doc.to_string(), json!({"args":[1,2]}), &sqlite()).unwrap(),
        json!([{"total":3}])
    );
}

#[test]
fn sqlite_shares_one_connection_across_calls_but_isolates_runs() {
    let files = [
        (
            "main",
            r#"exec "CREATE TABLE t (id INT)" [] return call insert 42"#,
        ),
        (
            "insert",
            r#"int x exec "INSERT INTO t VALUES (?)" x return query "SELECT id FROM t" []"#,
        ),
    ]
    .into_iter()
    .map(|(n, s)| (n.to_owned(), s.to_owned()))
    .collect();
    let p = Project::compile(&files).unwrap();
    for _ in 0..2 {
        assert_eq!(
            p.function("main")
                .unwrap()
                .run_with_access(&json!({}), &sqlite())
                .unwrap(),
            json!([{"id":42}])
        );
    }
}

#[test]
fn sqlite_checks_limits_access_and_statement_kind() {
    for (src, code) in [
        (r#"return query "SELECT ? AS x" []"#, "sql_params"),
        (r#"return query "SELECT 1 AS x,2 AS x" []"#, "sql_columns"),
        (r#"return query "SELECT X'0102' AS data" []"#, "sql_type"),
        (r#"return query "SELECT 1; SELECT 2" []"#, "sqlite"),
        (r#"return query "CREATE TABLE t(x)" []"#, "sql_mode"),
        (r#"exec "SELECT 1" [] return 0"#, "sql_mode"),
        (
            r#"exec "ATTACH DATABASE ':memory:' AS second" [] return 0"#,
            "sqlite",
        ),
        (r#"exec "COMMIT" [] return 0"#, "sqlite"),
        (r#"return query "PRAGMA database_list" []"#, "sqlite"),
        (
            r#"return query "WITH RECURSIVE i(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM i WHERE n<10001) SELECT n FROM i" []"#,
            "sql_limit",
        ),
        (r#"return query "SELECT 1e999 AS n" []"#, "non_finite"),
    ] {
        let err = run(src, json!({}), &sqlite()).unwrap_err();
        assert_eq!(err.code, code, "{src} {err}");
        assert!(err.path.starts_with("source:"));
    }
    let src = r#"return query "SELECT 1" []"#;
    assert_eq!(
        run(src, json!({}), &Access::default()).unwrap_err().code,
        "database_disabled"
    );
    let mut access = sqlite();
    assert!(access.option("--mysql", "ALT").is_err());
    let mut access = Access::default();
    assert!(
        access
            .option("--mysql", "AICODE_MISSING_TEST_CONFIG_061")
            .unwrap()
    );
    assert_eq!(
        run(src, json!({}), &access).unwrap_err().code,
        "mysql_config"
    );
}

#[test]
fn network_grants_match_protocol_authority_and_port() {
    let mut access = Access::default();
    for value in [
        "*",
        "https://user@example.test",
        "https://example.test/path",
        "http://host:0",
        "tcp://example.test:1",
        "udp://127.0.0.1:0",
        "ftp://example.test",
    ] {
        assert_eq!(
            access.allow_network(value).unwrap_err().code,
            "network_origin",
            "{value}"
        );
    }
    access.allow_network("https://example.test").unwrap();
    access.allow_network("tcp://127.0.0.1:12345").unwrap();
    for url in [
        "https://example.test.other",
        "https://example.test:8080",
        "http://example.test",
    ] {
        assert_eq!(
            run("str url return fetch url", json!({"url":url}), &access)
                .unwrap_err()
                .code,
            "network_denied"
        );
    }
    assert_eq!(
        run(
            r#"return udp "udp://127.0.0.1:12345" "ping""#,
            json!({}),
            &access
        )
        .unwrap_err()
        .code,
        "network_denied"
    );
    for opts in [
        json!({"headers":{"Host":"other"}}),
        json!({"method":"TRACE"}),
        json!({"body":"x"}),
        json!({"headers":{"x":"bad\nvalue"}}),
    ] {
        let err = run(
            r#"json opts return http "https://example.test/" opts"#,
            json!({"opts":opts}),
            &access,
        )
        .unwrap_err();
        assert_eq!(err.code, "http_options");
    }
}

// A single local endpoint captures the exact HTTP request sent by the client.
fn serve(reply: Vec<u8>) -> (String, Access, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let mut access = Access::default();
    access.allow_network(&origin).unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut request = String::new();
        let mut count = 0;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                count = n.trim().parse().unwrap();
            }
            request.push_str(&line);
            if line == "\r\n" {
                break;
            }
        }
        let mut bytes = vec![0; count];
        reader.read_exact(&mut bytes).unwrap();
        request.push_str(&String::from_utf8(bytes).unwrap());
        let _ = stream.write_all(&reply);
        request
    });
    (format!("{origin}/items?q=one"), access, worker)
}

#[test]
fn fetch_preserves_status_headers_and_does_not_follow_redirects() {
    let (url,access,worker)=serve(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/private\r\nContent-Length: 4\r\n\r\nnext".to_vec());
    let result = run("str url return fetch url", json!({"url":url}), &access).unwrap();
    assert!(
        worker
            .join()
            .unwrap()
            .starts_with("GET /items?q=one HTTP/1.1")
    );
    assert_eq!(result["status"], 302);
    assert_eq!(result["body"], "next");
    assert_eq!(result["headers"]["location"], "http://127.0.0.1:1/private");
}

#[test]
fn json_post_and_custom_methods_round_trip() {
    let (url, access, worker) =
        serve(b"HTTP/1.1 201 Created\r\nContent-Length: 7\r\n\r\n{\"n\":7}".to_vec());
    let src = r#"str url json data set r post url data return parse as str get r "body""#;
    let result = run(src, json!({"url":url,"data":{"name":"Ada"}}), &access).unwrap();
    assert_eq!(result, json!({"n":7}));
    let sent = worker.join().unwrap();
    assert!(sent.starts_with("POST "));
    assert!(
        sent.to_lowercase()
            .contains("content-type: application/json")
    );
    assert!(sent.ends_with(r#"{"name":"Ada"}"#));
    let (url, access, worker) =
        serve(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec());
    let src = include_str!("../examples/request.ai");
    let result = run(
        src,
        json!({"url":url,"options":{"method":"PATCH","headers":{"X-Test":"yes"},"body":"hello"}}),
        &access,
    )
    .unwrap();
    assert_eq!(result["status"], 404);
    let sent = worker.join().unwrap();
    assert!(
        sent.starts_with("PATCH ")
            && sent.ends_with("hello")
            && sent.to_lowercase().contains("x-test: yes")
    );
}

#[test]
fn http_size_and_encoding_limits() {
    for (bytes, code) in [
        (vec![0xff], "encoding"),
        (vec![b'a'; MAX_BYTES + 1], "size_limit"),
    ] {
        let mut response =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", bytes.len()).into_bytes();
        response.extend(bytes);
        let (url, access, worker) = serve(response);
        let err = run("str url return fetch url", json!({"url":url}), &access).unwrap_err();
        worker.join().unwrap();
        assert_eq!(err.code, code);
    }
}

#[test]
fn tcp_and_udp_exchange_with_loopback() {
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let stream = format!("tcp://{}", tcp.local_addr().unwrap());
    let datagram = format!("udp://{}", udp.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let (mut s, _) = tcp.accept().unwrap();
        let mut text = String::new();
        s.read_to_string(&mut text).unwrap();
        s.write_all(text.to_uppercase().as_bytes()).unwrap();
        drop(s);
        let mut buf = [0; 128];
        let (size, peer) = udp.recv_from(&mut buf).unwrap();
        udp.send_to(&buf[..size], peer).unwrap();
    });
    let mut access = Access::default();
    access.allow_network(&stream).unwrap();
    access.allow_network(&datagram).unwrap();
    let p = include_str!("../examples/echo.ai");
    assert_eq!(
        run(
            p,
            json!({"endpoint":stream,"message":"ping","datagram":false}),
            &access
        )
        .unwrap(),
        "PING"
    );
    assert_eq!(
        run(
            p,
            json!({"endpoint":datagram,"message":"hello","datagram":true}),
            &access
        )
        .unwrap(),
        "hello"
    );
    worker.join().unwrap();
}
