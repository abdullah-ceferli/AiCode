--db-read FILE for SQLite queries only. --db FILE or --mysql ENV_NAME for both operations.
exec sql params | query sql params
Use ? placeholders. Params are a scalar, a list or a JSON array. [] means no parameters. query returns a JSON array of row objects.
str name return query "SELECT id FROM users WHERE name = ?" name
