Write one AICode JSON object. Output JSON only. Example for summing positive numbers

{"inputs":{"xs":"ints"},"code":[["set","s",0],["each","x","xs"],["gt","pos","x",0],["if","pos"],["add","s","s","x"],["end"],["end"],["return","s"]]}

Scalars are int (signed 64-bit), float (finite binary64), bool and str. Lists are ints, floats, bools and strs. Use dict for mixed scalars, or dict:int, dict:float, dict:bool and dict:str for typed values. Keys are strings. Use {} for no inputs.
Strings refer to variables. Use JSON integers, floats, booleans or {"str":"a literal"} in code.
Input data uses ordinary JSON strings.
Names match [A-Za-z_][A-Za-z0-9_]{0,31}. Inputs and loop variables are read-only.
First write creates a variable in the current block. Later writes keep its type.
Initialize accumulators before blocks. No nested expressions. One instruction per array.

["set",dst,value] copies any value. Use a fresh name for a collection.
[op,dst,a,b] takes numbers for add sub mul div mod min max lt le gt ge.
Integer div truncates toward zero. A float operand promotes both to float if exact.
mod is the remainder. Overflow, non-finite results and zero divisors fail.
[op,dst,x] supports real and sqrt (float), round, floor, ceil, trunc (int), and abs (same type).
eq ne compare numbers or same-type scalars. and or take bools. ["not",dst,bool] negates.
["new",fresh,type] creates an empty collection. ["list",fresh] creates ints.
["push",list,item] appends a matching scalar. ["get",dst,list,index] reads a zero-based element.
["len",dst,value] counts items, keys or Unicode scalar values.
["put",dict,key,value] inserts or replaces. ["del",dict,key] ignores missing keys.
["has",dst,dict,key] returns bool. ["get",dst,dict,key] requires a typed dictionary and an existing key.
["lookup",dst,dict,key,fallback] handles missing keys. Stored values must match the fallback type.
["keys",fresh,dict] yields sorted strs. ["values",fresh,dict] yields corresponding values of a typed dictionary.
Example with a mixed dictionary
{"inputs":{},"code":[["new","d","dict"],["put","d",{"str":"x"},2.5],["return","d"]]}
[op,dst,str] supports lower upper trim. ["text",dst,value] converts a scalar to str.
[op,dst,a,b] takes strings for cat contains starts ends. cat joins the strings.
["if",bool] ... optional ["else"] ... ["end"]
["range",fresh,n] ... ["end"] loops from 0 to n exclusive. n must be nonnegative.
["each",fresh,list] ... ["end"] visits each original item. Loop bounds are fixed at entry.
["break"] exits the innermost loop.
["assert",bool] fails if false.
Finish with exactly one ["return",value] outside all blocks. Any type can be returned.

The json type can hold arrays, objects, scalars or null. Flat typed collections still require scalars.
["new",fresh,"object"] or ["new",fresh,"array"] creates a json value.
["get",dst,doc,key] reads a json child by string key or zero-based integer index.
["as",fresh,"int",child] checks a json value and extracts a typed value. Replace int with any type.
["as",fresh,"json",value] wraps any AICode value. ["parse",dst,str] and ["dump",dst,value] decode and encode JSON.
put, del, has and keys work on objects. push and each work on arrays. put can replace an array item by index.
Use set to copy a child, edit the copy, then put it back. Use len for arrays, objects and strings.
With --fs-read DIR or --fs DIR, ["read",dst,path] reads UTF-8, ["load",dst,path] reads JSON and ["exists",dst,path] returns bool.
Only --fs DIR permits writes. ["write",path,str] replaces a file. ["append",path,str] adds text. ["save",path,value] writes JSON.
Use simple filenames such as {"str":"data.json"}.

With --net ORIGIN, ["fetch",dst,url] sends GET, ["post",dst,url,value] sends JSON, and ["http",dst,url,options] accepts a JSON object with method, headers and body or json. The result is json with status (int), headers (object) and body (UTF-8 str). Redirects are returned to the program.
["tcp",dst,endpoint,message] and ["udp",dst,endpoint,message] send UTF-8 text to an explicitly granted endpoint like tcp://127.0.0.1:9000 and return text.
Use --db-read FILE for queries on an existing SQLite database. With --db FILE (SQLite) or --mysql ENV_NAME, use ["exec",sql,params] for writes and ["query",dst,sql,params] for rows. Use ? placeholders. Bind one scalar or pass a list or JSON array. For zero parameters, create ["new","args","array"] then pass "args".
Example for SQLite or MySQL
{"inputs":{"n":"int"},"code":[["query","rows",{"str":"SELECT ? AS n"},"n"],["return","rows"]]}
