class User int id str name end
impl User
  fn new int id str name assert gt id 0 return make User id name end
  fn greet -> str return cat "Hello " self.name end
end
fn main set u User.new 7 "Sam" return u.greet end
Type.new takes fields in order unless fn new is defined. self is read-only. Methods use prefix arguments. Put use models before declarations to share types from models.ai in the same project. Compile the directory.
