AICode only. Example
floats xs return sum filter xs x gt x 0
Inputs int float bool str ints floats bools strs dict dict:int dict:float dict:str dict:bool json
Prefix. Unary not len sum prod range text trim lower upper real round floor ceil trunc abs sqrt keys values
Binary add sub mul div mod min max lt le gt ge eq ne and or get cat contains starts ends has
if test yes no | map xs x expr | zip xs ys x y expr | call name args
filter/count/any/all xs x test | lookup dict key fallback
const name expr | set var expr | list var | push var expr | assert test | break
new var type | put var key expr | del var key
if test ... else ... end | each x xs ... end | range i n ... end
Inputs read-only. Lists zero-based. JSON quotes for strings and keys. Mixed dict reads use lookup. Finish with return expr.
