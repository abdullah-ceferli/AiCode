async fn square int n -> int return mul n n end
fn main
  spawn a call square 3
  spawn b call square 4
  return add await a await b
end
# Start up to 8 tasks per run. Await each once. Use await call square 3 for one inline call.
# Recover a failed worker with try await a catch err 0.
