routes.json {"middleware":["guard"],"routes":{"GET /items/:id":"show","POST /items":["check","add"]}}
Handlers take json req or no input. get req "params" | "query" | "body" | "headers" | "context" | "method" | "path". Return data or {"status":201,"body":data}. Middleware returns true, false (403), {"next":context} or a response.
aicode request DIR GET /items/7 | aicode --db app.db serve DIR 8080
