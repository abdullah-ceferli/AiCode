aicode init app
aicode add app std:math
aicode env app dev
aicode --env dev add app std:stats
aicode --env dev --locked test app
aicode env app
Commit aicode.json and aicode.lock. Use aicode install app to restore packages.
