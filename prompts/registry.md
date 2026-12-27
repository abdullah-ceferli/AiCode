aicode version lib 1.0.0
aicode --registry local publish lib tools
aicode --registry local search tools
aicode --registry local add app reg:tools@^1.0.0
aicode --registry local --locked run app
aicode --registry local update app tools
Local registry only. Initialize lib and app first. Use call tools.NAME in app.
