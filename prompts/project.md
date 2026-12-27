Use one function per .ai or fn NAME inputs [-> TYPE] body end blocks. Entry main. call name args or call library.name args in input order.
Recursive functions require -> TYPE. Max 32 active calls. Use if for the base case.
const NAME literal before fn blocks is shared. Inside a body const NAME expr is read-only.
fn main int n return call fact n end
fn fact int n -> int return if le n 1 1 mul n call fact sub n 1 end
In session send one JSON object per line. Edits stay in memory. Use body to keep inputs or edit for full source.
{"describe":"main"} returns named inputs, output type and possible I/O. Use api for call order.
{"focus":["fee"]}
{"body":{"fee":"return mul n 2"},"run":"fee","input":{"n":3},"expect":6}
