Compares a schema with a database and returns the changes that would make the database match.

`Core\Db\Schema::planAgainst` returns a `Core\Db\Plan`. Its `steps()` are the changes, in the order
they must run. An empty plan means that the database already matches. Making a plan only reads.
Each step has its SQL, a grade, and a sentence that explains the grade. The grade says how risky
the step is. `Core\Db\Schema::applySafe` runs a plan.

On MySQL and MariaDB, an `instant` column is a `DATETIME(6)` with the time in UTC. A `TIMESTAMP`
column stops at the year 2038, so a plan never creates one. A plan also leaves an existing
`TIMESTAMP` column as it is. A `text(n)` column is a `VARCHAR` up to 16,383 characters. Above that,
it is one of the larger MySQL text types: `MEDIUMTEXT` up to 4,194,303 characters, then `LONGTEXT`.

**Good to know:** a plan never removes a table or a column. The plan lists that step, and its
`isRefused()` returns `true`. No method runs it.

**The examples below** show what a schema would change in an empty database, read the grade of each
step, and run the check that a program does when it starts.
