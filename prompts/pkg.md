aicode init DIR
aicode add DIR std:math std:stats std:lists std:strings std:records
aicode add DIR alias=../local_library
aicode std PREFIX | aicode api DIR PREFIX
Use a project directory for linked functions. Example
floats xs return call stats.mean xs
aicode list DIR | aicode install DIR | aicode update DIR alias | aicode remove DIR alias
