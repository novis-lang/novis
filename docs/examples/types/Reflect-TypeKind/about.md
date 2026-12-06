`Core\Reflect::TypeKind` is the kind of a value while the program runs. The method
`Core\Reflect::typeOf` returns it. Use it with a `mixed` variable, which can contain a value of any
type. The type `mixed` does not tell you the kind of the value, and `typeOf` does.

`Core\Reflect::TypeKind` is declared in the class `Core\Reflect`. It has eleven cases: `Null`, `Bool`,
`Int`, `Uint`, `Float`, `Decimal`, `Text`, `Bytes`, `Array`, `Object` and `Class`. Every value matches
exactly one case. So a `match` that lists all eleven needs no default arm.

**Good to know:** a `uint` is `Uint`, not `Int`. A `decimal` is `Decimal`, never `Float`. A `bytes`
value is `Bytes`, not `Text`. A callable is an object, so its case is `Object`. A `class<T>` value
names a class, not an instance of one, so its case is `Class`.
