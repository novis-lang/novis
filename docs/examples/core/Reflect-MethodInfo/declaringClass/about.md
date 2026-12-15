Returns the full name of the class that declares the method.

`declaringClass()` returns the name with its namespace, such as `Shop\Billing\Invoice`. A class
that is not in a namespace has only its own name, such as `Invoice`.

`Core\Reflect\ClassInfo::methods` also lists the methods a class inherits. An inherited method
returns the name of the parent class that declares it. A method that a child class overrides
returns the name of the child class. Compare the result with the class name to find the methods a
class declares itself.

**The examples below** print the class that declares each method, show an overridden method in a
namespace, and list only the methods that a class declares itself.
