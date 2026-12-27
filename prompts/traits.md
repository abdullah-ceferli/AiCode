trait Priced fn total int n -> int end
class Item private int price end
impl Item
  public fn new int p assert ge p 0 return make Item p end
end
impl Priced for Item
  fn total int n -> int return mul self.price n end
end
fn quote<T:Priced> T item int qty -> int return item.total qty end
fn main return call quote<Item> Item.new 250 3 end
# interface is a synonym for trait. Use fn id<T> T x -> T return x end and call id<int> 7. Type arguments are explicit. Private functions stay in the file. Private fields and methods stay in the owning impl.
