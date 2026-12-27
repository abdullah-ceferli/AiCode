Before fn blocks, declare types in dependency order. Start with use models for types from models.ai. Max 32 visible types.
type Id int
enum State Ready Sent end
struct Parcel Id id State state end
fn main Parcel p -> Parcel return make Parcel Parcel.id p State.Sent end
Aliases use built-in types. Enum values are strings. Structs are exact JSON objects. make takes fields in order. Type.field expr reads a typed field. as Type jsonExpr validates JSON. Declare -> Type to check results.
