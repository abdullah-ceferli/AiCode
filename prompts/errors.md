json data
set value try get data "count" catch e none
return if present value unwrap int value 0
# some 5 wraps 5 as json. none is null. try EXPR catch err FALLBACK is lazy.
# Block form: try ... throw "message" catch err ... end. Use get err "code", "message" or "path".
