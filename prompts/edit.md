brief DIR NAME... shares templates. In @ lines replace bare ? words left to right with values after each : name.
session DIR takes JSON lines. Changes stay in memory. An error rejects the whole edit.
session DIR --test loads cases.json once and checks every edit. {"test":true} reruns the suite.
{"brief":["fee","tax"]}
{"patch":{"fee":["mul n 2","mul n 3"]},"run":"fee","input":{"n":4},"expect":12}
{"fix":{"fee":"int n retrun mul n 3"},"run":"fee","input":{"n":4},"expect":12}
{"source":"fee"}
Patch matches one unique word sequence. Fix accepts one full function. Use fix FILE [CASES] [--write] on disk.
