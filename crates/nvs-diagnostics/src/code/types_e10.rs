//! The type checker's codes, continued from `types_e08.rs`: `E10xx`. The
//! `E08xx` range filled at `E0899`.
//!
//! A new code here takes the highest number in this file plus one, never a
//! hole: a hole is a retired number. A code outside `E10xx` fails the
//! crate's tests.

codes! {
    range = "E10";

    /// A method's route attributes that do not pair:
    /// `#[Core\Router\Params]` with no `#[Core\Router\Target]` in the same
    /// method, or a second of either
    /// (`rule:routing/a-route-target-parameter-is-checked-like-a-link`). A
    /// `Params` array is checked against the route its `Target` names, so one
    /// with no `Target`, or with two to choose from, has nothing to be checked
    /// against.
    pub const E_ROUTE_ATTRIBUTES_DO_NOT_PAIR: Code = Code::new("E1000").card(
        "A method can have one `#[Core\\Router\\Target]` parameter and one \
         `#[Core\\Router\\Params]` parameter. The `Params` array is checked against the route \
         that the `Target` parameter gets, so a method with `Params` also needs a `Target`. \
         Delete the extra attribute, or add the missing `#[Core\\Router\\Target]`.",
    );
    /// `implements Revocable` on a class that has a parent class
    /// (`rule:classes/revocable-objects`). Only a root class opts in, so an
    /// access through a class type that is not revocable needs no check. The
    /// help names the root class, which is often in another file, so the code
    /// has no quick fix.
    pub const E_REVOCABLE_BELOW_ROOT: Code = Code::new("E1001").card(
        "Only a class with no parent class can implement `Revocable`. Every subclass of that \
         class is then revocable too. Write `implements Revocable` on the root class. The root \
         class is the class at the top of the hierarchy. Delete it from the subclass.",
    );
    /// An interface that extends `Revocable`
    /// (`rule:classes/revocable-objects`). An enum that implements it already
    /// takes `rule:enums/no-class-machinery`'s error, and gets no second one.
    pub const E_REVOCABLE_NOT_A_CLASS: Code = Code::new("E1002").card(
        "Only a class can implement `Revocable`. An interface cannot extend it. Write \
         `implements Revocable` on the root class of each class that should be revocable.",
    );
    /// A class that declares `revoke` or `isRevoked` while it is revocable
    /// (`rule:classes/revocable-objects`). The runtime runs both methods, and
    /// the one exception to `rule:classes/interface-default-methods`'
    /// override is that a class cannot replace them.
    pub const E_REVOCABLE_METHOD_DECLARED: Code = Code::new("E1003").card(
        "A revocable class cannot declare `revoke()` or `isRevoked()`. `Revocable` provides \
         both methods, and a class cannot replace them. Rename your method, or delete it and \
         use the one `Revocable` provides.",
    );
    /// An `attribute` declaration in a program whose `on` list names a site no
    /// retrieval reads: `interface`, `enum`, `hook`, `constant` or `case`
    /// (`rule:attributes/an-attribute-is-declared-with-its-sites`). Reported
    /// once at the declaration, so no use of it is refused one by one. It
    /// replaces `E0871`.
    pub const E_ATTRIBUTE_SITE_NOT_READ: Code = Code::new("E1004").card(
        "An attribute declared in a program can list only `class`, `method`, `property` and \
         `parameter` after `on`. `Core\\Attributes` reads an attribute only on those four. \
         Delete the other word from the `on` list.",
    );
    /// A name after `#[` that is a class, an interface, an enum or a `type`
    /// alias, not an `attribute` declaration
    /// (`rule:attributes/an-attribute-is-declared-with-its-sites`). It
    /// replaces `E0726`.
    pub const E_NOT_AN_ATTRIBUTE_DECLARATION: Code = Code::new("E1005").card(
        "Only the name of an attribute declaration can follow `#[`. This name is a class, an \
         interface, an enum or a `type` alias. Declare the attribute with \
         `attribute Name on method { field: string }`, and use that name.",
    );
    /// An attribute declared in a class or interface body, used outside that
    /// type's descendants
    /// (`rule:attributes/an-attribute-is-declared-with-its-sites`). The owner
    /// itself is not one of its descendants.
    pub const E_ATTRIBUTE_OUTSIDE_ITS_OWNER: Code = Code::new("E1006").card(
        "This attribute is declared inside a class or an interface. It can be used only on a \
         class that extends or implements that type, and on the methods, properties and \
         parameters of such a class. Move the attribute, or declare it outside the type.",
    );
    /// A short attribute name that the owner chain and the namespace or a
    /// `use` import both give
    /// (`rule:attributes/an-attribute-is-declared-with-its-sites`). Neither is
    /// chosen silently, and the message names both qualified forms.
    pub const E_ATTRIBUTE_NAME_IN_TWO_SCOPES: Code = Code::new("E1007").card(
        "Two attribute declarations have this short name. One is declared in a parent class or \
         interface, and one in the namespace or in a `use` import. Write the full name of the \
         one you mean, such as `Storable::Index` or `Shop\\Index`.",
    );
    /// A `Core\Attributes::get<T>` or `::all<T>` or a
    /// `Core\Router\Match::attribute<T>` whose `T` is not an `attribute`
    /// declaration
    /// (`rule:attributes/a-retrieval-matches-the-declaration-it-names`), or a
    /// `Core\Program::classes` `withAttribute: X::class` whose `X` is not one
    /// (`rule:programs/classes`). It replaces the retired `E0729`.
    pub const E_ATTRIBUTE_TYPE_ARG_NOT_DECLARED: Code = Code::new("E1008").card(
        "The type that names an attribute must be the name of an attribute declaration. This is \
         the `T` of `Core\\Attributes::get`, `Core\\Attributes::all` and \
         `Core\\Router\\Match::attribute`, and the `withAttribute` filter of \
         `Core\\Program::classes`. A shape, a class or a `type` alias is not allowed there. \
         Write the name of the attribute you want to find.",
    );
    /// A `#[Core\Query]` parameter whose name a capture of the route's path
    /// also names
    /// (`rule:routing/a-query-parameter-is-declared-like-a-capture`). One
    /// parameter gets one value, so it is filled by the path or by the query
    /// string, never both. With this refused, every key of
    /// `Core\Router\Match::parameters()` names exactly one capture or one query
    /// value.
    pub const E_ROUTE_PARAM_CAPTURED_AND_QUERIED: Code = Code::new("E1009").card(
        "A route method's parameter gets its value from the path or from the query string, not \
         from both. This parameter has `#[Core\\Query]`, and the route's path also has a capture \
         with its name, such as `{id}` for `$id`. Delete `#[Core\\Query]` to read the value from \
         the path. Or delete the capture from the path to read it from the query string.",
    );

    /// A value written in a `Core\Router::url` call's `$params` array literal
    /// whose static type cannot be the type of the capture or `#[Core\Query]`
    /// parameter its key names (`rule:routing/link-target-and-params-are-checked`):
    /// a `Date` for a `uint`, an `int` for a `Date`, one `Parses` class for
    /// another. A `string` or `mixed` value passes, and so does a scalar whose
    /// text the parameter's conversion reads. `E0772` stays the code for a
    /// literal the conversion refuses.
    pub const E_ROUTE_LINK_VALUE_WRONG_TYPE: Code = Code::new("E1010").card(
        "A value in the `$params` of `Core\\Router::url` has a type that the route parameter \
         cannot take, such as a `Core\\Time\\Date` for a `uint` parameter. The route could not \
         read the link, so the program does not compile. Give a value of the parameter's type. \
         A `string` value is also allowed: the route checks its text when the link is followed.",
    );

    /// A member an `extend` block adds whose name is already a member of the
    /// same kind on its type or an ancestor, is added by another block to a
    /// related type, or is declared by a class or interface of the program that
    /// extends or implements the type
    /// (`rule:classes/an-extend-block-adds-members-to-a-type`). An added member
    /// never replaces or overrides anything, so a call reaches the same member
    /// whatever the receiver's static type is.
    pub const E_ADDED_MEMBER_COLLIDES: Code = Code::new("E1011").card(
        "An `extend` block adds a member whose name is already used. The type or one of its \
         parent types has a member with this name, or another `extend` block adds it, or a \
         class that extends the type declares it. An added member cannot replace another \
         member. Give the added member a different name.",
    );

    /// A method an `extend` block adds whose name is a member of a
    /// compiler-declared interface, such as `compareTo` or `toString`
    /// (`rule:classes/an-extend-block-adds-members-to-a-type`). An operator, a
    /// conversion, `foreach` or a route calls such a method by its name on an
    /// object of any class, and an added method is reached only by a call the
    /// compiler resolves. The roster is `nvs_hir::interfaces::RESERVED`, and the
    /// names are the members `nvs_types::iter_lib` seeds for it.
    pub const E_ADDED_NAME_RUNTIME_CALLS: Code = Code::new("E1012").card(
        "An `extend` block adds a method with a name that Novis itself calls, such as \
         `compareTo` or `toString`. Novis calls these methods by name, for example for `<` \
         or for a conversion to `string`. It never calls an added method this way, so the \
         method would not work as expected. Give the added method a different name.",
    );

    /// A method called through a union of classes where an `extend` block
    /// adds it to some classes but not from one block to every class
    /// (`rule:classes/an-added-member-never-changes-a-type`). Which member runs
    /// would otherwise depend on the class the value has, and an added
    /// method is never dispatched by class.
    pub const E_UNION_ADDED_MEMBER_NOT_SHARED: Code = Code::new("E1013").card(
        "A method is called on a value whose type is a union of classes, such as `A|B`. An \
         `extend` block adds this method to some of the classes, but no one block adds it to \
         every class. Test the value with `is` first, and call the method on one class. A block \
         that extends an interface all the classes implement adds the method to every class.",
    );

    /// A stored property an `extend` block adds to a type whose objects have
    /// no added slot: an interface, an enum, or a class that takes no slot
    /// (`rule:classes/an-added-property-lives-in-one-hidden-slot`).
    pub const E_ADDED_STORED_PROPERTY_NO_SLOT: Code = Code::new("E1014").card(
        "An `extend` block adds a property that stores a value, and the type cannot store it. \
         An interface and an enum cannot store an added value. Some classes cannot either, \
         such as the date and time values. A property with only a `get` hook works on every \
         type, because it computes its value on each read. To keep data with such a value, \
         write a class of your own with one property for the value and one for the data.",
    );

    /// A call through a `callable(static)` parameter passes, at a `static`
    /// position, a value that may not be the class the call named
    /// (`rule:statements/static-is-a-member-modifier`).
    ///
    /// The caller passed a function that takes the called class, which a
    /// subclass may be. The body does not know which class that is, so it may
    /// pass only a value that is the called class: the list
    /// that `E0741` holds a `static` return to. A call that passes it is
    /// proven where it is written and pays no run-time check.
    pub const E_STATIC_CALLBACK_ARGUMENT_NOT_CALLED_CLASS: Code = Code::new("E1015").card(
        "A method has a parameter of type `callable(static)`. The caller passes a function \
         that takes the class the method was called on. That class may be a subclass. So a \
         call to this function in the method body must pass `$this`, `new static(...)` or the \
         result of a method that returns `static`. To pass any other value, declare the \
         parameter as `callable`.",
    );

    /// A `match` over an enum, or a nullable enum, with no `default` arm, that
    /// does not name every case, and `null` for a nullable enum
    /// (`rule:expressions/a-match-over-an-enum-covers-every-case`). The message
    /// lists every missing case.
    pub const E_MATCH_MISSES_A_CASE: Code = Code::new("E1016").card(
        "A `match` over an enum must handle every case of the enum. This `match` has no \
         `default` arm, and no arm names one or more cases. The message lists those cases. If \
         the value can be `null`, an arm must also handle `null`. Add an arm for each missing \
         case, or add a `default` arm.",
    );

    /// The key type of `array<K, T>` is neither an enum nor `tainted string`
    /// (`rule:types/arrays`). Every other array has string
    /// keys already, so `array<T>` is the way to write it.
    pub const E_ARRAY_KEY_TYPE_NOT_ENUM: Code = Code::new("E1017").card(
        "An array type with two arguments, `array<K, T>`, needs an enum as its key type `K`. \
         The keys of that array are the cases of the enum. Every other array has `string` keys. \
         For those arrays, write `array<T>` with one argument. The only other key type is \
         `tainted string`, for keys that come from outside the program: \
         `array<tainted string, int>`.",
    );

    /// `$a[] = $v` where `$a` is an `array<E, T>` (`rule:types/arrays`). An
    /// append picks the next integer key, and an enum has no next case.
    pub const E_ENUM_KEYED_ARRAY_APPEND: Code = Code::new("E1018").card(
        "`$a[] = $value` adds a value under the next number key. The keys of an array of type \
         `array<E, T>` are the cases of the enum `E`, so there is no next key. Write the case \
         as the key: `$a[E::Case] = $value`.",
    );

    /// `#[TestOnly]` where production code would still need the declaration
    /// (`rule:testing/a-test-only-declaration-is-test-code`): a test-only method that overrides
    /// or implements a production method, a production method that overrides a test-only one, and
    /// a production type that extends or implements a test-only type, and a route or command on
    /// test-only code.
    pub const E_TEST_ONLY_IN_PRODUCTION_HIERARCHY: Code = Code::new("E1019").card(
        "Code marked `#[TestOnly]` is not in a program that `nvs run` or `nvs build` compiles. \
         So production code cannot depend on it. A production class cannot extend or implement a \
         test-only type. A test-only method cannot override a production method, because \
         production code calls that method. A method that overrides a test-only method must be \
         `#[TestOnly]` too. A test-only method cannot be a route or a command.",
    );

    /// A `catch` expression whose guarded expression or arm body is a call
    /// that returns `void` (`rule:expressions/catch-result-type`). The
    /// expression is the value of the guard or of an arm, so a part with none
    /// has nothing to give, whether the expression is used or written as a
    /// statement. `E0868` is the same refusal for a `match` arm.
    pub const E_VOID_IN_CATCH_EXPRESSION: Code = Code::new("E1020").card(
        "A `catch` expression gives a value: the value of the call before `catch`, or the value \
         of the arm that caught the error. A function that returns `void` gives no value, so it \
         cannot be one of these parts. To catch an error from such a call, write a `try` block: \
         `try { save(); } catch (IOError $e) { ... }`. Or return a value from the function.",
    );

    /// `static` written inside a tested type, as in `$xs is array<static>`,
    /// in a class that is not `final`
    /// (`rule:statements/static-is-a-member-modifier`). `is static` and
    /// `is ?static` test the class the call names, and a `static` deeper in
    /// the type would be tested against the declaring class instead.
    pub const E_STATIC_INSIDE_A_TESTED_TYPE: Code = Code::new("E1021").card(
        "In a test with `is`, `static` can only be the whole type: `$x is static` or \
         `$x is ?static`. These test the class that the method was called on. To test the \
         elements of an array, test each element with `is static` in a loop.",
    );

    /// A write to a local variable whose declared type binds `static`, such as
    /// `?static $found` or `array<static> $all`, in a class that is not
    /// `final`, with a value that is not provably the called class
    /// (`rule:statements/static-is-a-member-modifier`). The value must be one
    /// `E0741`'s list accepts. An `inout` pass of such a variable is refused
    /// too, because the method it is passed to may write any value of the
    /// declaring class.
    pub const E_STATIC_LOCAL_GETS_ANOTHER_CLASS: Code = Code::new("E1022").card(
        "A variable declared with `static` in its type, such as `?static $found` or \
         `array<static> $all`, may only contain objects of the class that the method was \
         called on. So each value written to it must be `$this`, `new static()`, `null`, a \
         call that returns `static`, or a variable tested with `if ($x is static)`. Such a \
         variable cannot be passed to an `inout` parameter. Declare the variable with `self` \
         to allow any object of the declaring class.",
    );

    /// An entry of a map written as a literal at `Core\Html::attributes`
    /// whose name, `class`, `id` or `style` would throw when the call runs
    /// (`rule:core-classes/html-attributes`). The message is the one the run
    /// would throw, from `nvs_stdlib::html::literal_fault`. A computed name or
    /// value is checked when the call runs.
    pub const E_ATTRIBUTE_LITERAL_INVALID: Code = Code::new("E1023").card(
        "`Core\\Html::attributes` checks each attribute. An attribute name cannot be empty or \
         contain whitespace, a control character, or any of `\" ' < > / = `` ` ``. A name that \
         starts with `on`, and `srcdoc`, are not allowed. A class or an `id` cannot be empty or \
         contain whitespace. A `style` declaration is written `property: value`. When the map \
         is written in the code, the compiler runs these checks, and the program does not \
         compile. The message is the one the call would throw. Correct the name or the value.",
    );

    /// `allowAnyUrl` at `Core\Html::attributes` written as something other
    /// than a literal `true` or `false`, or a literal `true` with a map whose
    /// type has a `tainted` entry (`rule:core-classes/html-attributes`).
    pub const E_ALLOW_ANY_URL_REFUSED: Code = Code::new("E1024").card(
        "`allowAnyUrl: true` writes every URL attribute, such as `href`, with any scheme, \
         including `javascript:`. So the option must be written in the code as `true` or \
         `false`, and a reader sees it at the call. A computed value does not compile. The \
         option is also not allowed with a map that may contain a visitor's text, a `tainted` \
         value. A visitor's `javascript:` link would run in the page. Leave the option out, \
         and `Core\\Html::attributes` leaves out every URL with an unsafe scheme.",
    );

    /// A `Core\Str` call with both `ignoreCase: true` and
    /// `ignoreCaseByLetter: true` written as literals
    /// (`rule:core-classes/ignore-case-folds-and-by-letter-lowercases`). The
    /// two options name two different comparisons, so a call cannot use both.
    /// Where either is computed, the member throws the same error at run time.
    pub const E_BOTH_CASE_OPTIONS: Code = Code::new("E1025").card(
        "`ignoreCase` and `ignoreCaseByLetter` cannot both be `true`. `ignoreCase: true` \
         compares the text as `Core\\Str::fold` changes it, so `ß` and `SS` are equal. \
         `ignoreCaseByLetter: true` compares it as `Core\\Str::lower` changes it, so `ß` and \
         `SS` are different. Delete one of the two options.",
    );

    /// `Core\Reflect::thisMethod()` written where no method body contains it
    /// — a script's own code, a property's default value or hook, a constant's
    /// value or an attribute argument — or its method reference
    /// `Core\Reflect::thisMethod`
    /// (`rule:classes/this-method-names-the-method-that-contains-it`). The
    /// compiler replaces the call with the method's name, so a place with no
    /// method has no name to write, and a callable would be called somewhere
    /// else.
    pub const E_THIS_METHOD_OUTSIDE_A_METHOD: Code = Code::new("E1026").card(
        "`Core\\Reflect::thisMethod()` returns the name of the method that contains the call. \
         This call is not inside a method body, so there is no name to return. A property \
         hook, a property's default value, a constant and an attribute are not methods. Write \
         the name as a string in quotes there. A method reference, `Core\\Reflect::thisMethod` \
         with no `()`, is not allowed either. Call the method, and store the string it returns.",
    );

    /// A `Core\Program::classes` filter whose value is not a non-empty literal
    /// (`rule:programs/classes`): a variable, a call, an empty string or an
    /// empty array. The compiler answers the query, so a value known only
    /// when the program runs could not change the list.
    pub const E_CLASS_QUERY_FILTER_NOT_LITERAL: Code = Code::new("E1027").card(
        "Each filter of `Core\\Program::classes` must be written directly in the call. Write a \
         string in quotes, such as `hasMethod: 'render'`, or `X::class`, such as \
         `withAttribute: Route::class`. `alsoIs` takes an array of `X::class`, such as \
         `alsoIs: [Auditable::class]`. A variable or a function call is not allowed. Novis \
         finds the classes when it compiles the program, and the value of a variable is known \
         only when the program runs. An empty string and an empty array are not allowed \
         either. To use no filter, leave the option out.",
    );

    /// A read of `matches` on a `Core\Program\FoundClass` row whose query
    /// wrote no `withAttribute` (`rule:programs/classes`). The row's `A` is
    /// `null`, so every entry's `attribute` would be `null` and the list
    /// would always be empty.
    pub const E_CLASS_QUERY_MATCHES_WITHOUT_ATTRIBUTE: Code = Code::new("E1028").card(
        "`matches` lists the places where the attribute of `withAttribute` is written on the \
         class. This row comes from a `Core\\Program::classes` query without `withAttribute`, so \
         it has no `matches`. Add the filter to the query, such as \
         `{ withAttribute: Route::class }`. To read the attributes of any class, use \
         `Core\\Reflect\\ClassInfo::forClass($class->name)`.",
    );

    /// A `withAttribute` filter naming an attribute declaration whose `on`
    /// list has none of `class`, `method` and `property`
    /// (`rule:programs/classes`). The query reads only those three places,
    /// so it could never list a class.
    pub const E_CLASS_QUERY_ATTRIBUTE_NEVER_READ: Code = Code::new("E1029").card(
        "`withAttribute` lists the classes where the attribute is written on the class, on one \
         of its methods or on one of its properties. This attribute may not be written on any of \
         these places, so the list is always empty. Name an attribute whose `on` list has \
         `class`, `method` or `property`.",
    );

    /// `#[Core\Route\Moved]` on a method with no `#[Route]`
    /// (`rule:routing/a-moved-route-redirects`). An old path redirects to the
    /// method's current path, and a method with no route has none.
    pub const E_MOVED_WITHOUT_ROUTE: Code = Code::new("E1030").card(
        "`#[Core\\Route\\Moved]` sends a request for an old path to the current path of the \
         route. This method has no `#[Route]`, so it has no current path. Add the `#[Route]`, \
         or delete the `#[Core\\Route\\Moved]`.",
    );

    /// `#[Core\Route\Moved]` with no `from` (`rule:routing/a-moved-route-redirects`).
    pub const E_MOVED_ROUTE_INCOMPLETE: Code = Code::new("E1031").card(
        "`#[Core\\Route\\Moved]` needs the old path in `from`, such as \
         `#[Core\\Route\\Moved(from: \"/user/{id}\")]`.",
    );

    /// A `#[Core\Route\Moved]` path whose captures are not the route's own
    /// (`rule:routing/a-moved-route-redirects`): a name differs, or a capture
    /// is optional in one path and not in the other. Each capture of the old
    /// path fills the capture of the same name in the current path.
    pub const E_MOVED_ROUTE_CAPTURES: Code = Code::new("E1032").card(
        "The old path in `from` must have the same captures as the current path of the route. \
         A request to the old path goes to the current path, and each value goes into the \
         capture with the same name. For `#[Route(path: \"/users/{id}\", ...)]`, write \
         `#[Core\\Route\\Moved(from: \"/user/{id}\")]`. A capture written `{name?}` or \
         `{name...}` must be written the same way in both paths.",
    );

    /// A `#[Core\Route\Moved]` path with the same shape as the route's current
    /// path (`rule:routing/a-moved-route-redirects`). The redirect would send a
    /// request to the same path again.
    pub const E_MOVED_ROUTE_IS_CURRENT: Code = Code::new("E1033").card(
        "The old path in `from` is the current path of the route. A request to it would go to \
         the same path again. Write the path the route had before, or delete the \
         `#[Core\\Route\\Moved]`.",
    );

    /// `is` or `as` with a generic class whose type arguments the value's own
    /// type does not prove (`rule:types/type-test`). An object carries its
    /// class and no type arguments, so the test would answer for the class
    /// alone and a wrong argument would read a value at a wrong type.
    pub const E_TYPE_ARGUMENTS_NOT_CHECKED: Code = Code::new("E1034").card(
        "An object does not keep its type arguments while the program runs. So `is` and `as` \
         cannot check that a `mixed` value is an `Iterator<int>` and not an `Iterator<string>`. \
         For an iterator, write `mixed` and check each value: \
         `if ($m is Iterator<mixed>) { foreach ($m as mixed $v) { if ($v is int) { ... } } }`. \
         For a `Core` collection such as `Core\\ObjectMap<string, int>`, declare the full type \
         where the value is stored, and not `mixed` or `object`.",
    );

    /// A class or an interface that is both halves of an iteration pair at
    /// different types, or one half at a `secret` type and again through an
    /// interface that gives it no type
    /// (`rule:iteration/concrete-generic-implements`).
    pub const E_ITERATION_PAIR_AT_TWO_TYPES: Code = Code::new("E1035").card(
        "A class can be an `Iterable` and an `Iterator` at the same time, but only of the same \
         type. `Iterable<string>` and `Iterator<int>` on one class is an error. The same is true \
         for `KeyedIterable` and `KeyedIterator`. Write the same types for both, or implement \
         only one of them. An interface that extends `Iterator` gives each value as `mixed`. A \
         class of `secret` values cannot implement such an interface.",
    );

    /// `secret` entries given to a `Core\Arr` member that searches by value
    /// (`rule:security/secret-comparison-is-constant-time`). The search stops at
    /// the first byte that differs, so its time would tell a client how much
    /// of a guess is right. The `Core\Str` comparisons refuse a `secret` by
    /// their parameter types; `array<T>` takes one, so the call is checked.
    pub const E_SECRET_SEARCHED: Code = Code::new("E1036").card(
        "`Core\\Arr::contains`, `keyOf`, `difference` and `intersection` cannot compare `secret` \
         values. The time of such a search depends on how many characters at the start are \
         equal, so a client could use it to guess the secret. Compare each value with `==`, \
         which always takes the same time for a `secret`: \
         `Core\\Arr::any($keys, fn(secret string $key) => $key == $given)`.",
    );

    /// An expression whose own type has too many parts or levels
    /// (`rule:types/var-inference`). Each part is written out once per use,
    /// so a few lines that use the one before twice make a type of millions.
    pub const E_INFERRED_TYPE_TOO_LARGE: Code = Code::new("E1037").card(
        "The type of a value may have at most 10,000 parts and 128 levels. The type of an \
         anonymous object contains the type of each of its fields. So a few lines that each use \
         the object before them twice make a very large type. Use a class for a part of the \
         value.",
    );
}
