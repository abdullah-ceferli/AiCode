--net ORIGIN grants one destination. fetch url | post url value (JSON) | http url options
Options are json with method, headers and optional body (text) or json. HTTP returns json with status headers body. Decode with parse as str get r "body".
tcp "tcp://127.0.0.1:9000" "hello" or udp "udp://127.0.0.1:9000" "hello" returns str.
