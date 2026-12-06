Replaces several different texts in a string with one call.

`Core\Str::replaceAll` takes a string and an array of pairs. Each key is a text to find, and its
value replaces it: `replaceAll("{name} is here", ["{name}" => "Anna"])` gives `"Anna is here"`.

The string is read once, from left to right. The new text is not searched again, so
`["left" => "right", "right" => "left"]` makes the two words change places. Where several keys
match at the same place, the longest key is used. An empty key is ignored.

A key never matches half of a character. `"\r\n"` counts as one character, so the key `"\r"` does
not match inside it. To change Windows line ends, add `"\r\n"` as a key of its own.

`ignoreCase: true` lets upper-case and lower-case letters match each other, and `"ß"` matches
`"SS"`. `ignoreCaseByLetter: true` compares each letter in lower case, so `"ß"` does not match
`"SS"`. With a case option, two keys can match the same text. Then the key written first is used.

To replace one text, use `Core\Str::replace`.
