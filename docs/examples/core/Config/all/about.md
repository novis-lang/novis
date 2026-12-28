Gives every setting in force for this request, as one array.

The keys are the dotted names a configuration file uses, such as `limits.memory` or `log.level`, and
they are sorted by name. Every value is text, written the way the configuration file writes it.

If the configuration file does not set a setting, the array has its built-in default. If your program
changed a setting with `Core\Config::set`, the array has the new value. Each setting of a group has
its own key, such as `limits.memory`. The group name alone, such as `limits`, is not a key. A setting
whose value is a list is not in the array.

**Good to know:** the array is a copy. Changing it changes no setting. A secret
setting, such as `db.main.password`, has the value `<secret>`. `Core\Config::get` returns the real value.
