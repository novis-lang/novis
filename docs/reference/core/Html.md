---
summary: HTML as a page writes it — the ``html`…` `` template, `Core\Html\Markup`, escaping, sanitizing and parsing
keywords: html, markup, template, html template, page, view, render, escape, escaping, xss, html entities, sanitize, parse
---

`Core\Html\Markup` is the one type an HTTP request writes raw; every `string` written into a
page is escaped. A `Markup` is made in three ways: an ``html`…` `` template, whose text is trusted
because it was written in the source and whose `{$…}` holes are escaped; `Core\Html::escape`,
which escapes a string; and `Core\Html::sanitize`, which rebuilds an untrusted document with
only its safe parts. `+` joins two `Markup` values and `Core\Html::join` joins a list; `.` on a
`Markup` is a compile error. `Core\Html::toSource` is the only way back to a `string`, and it
takes a written reason. `Core\Html::fromSource` turns HTML text that your program trusts into a
`Markup`, such as a template file or a fragment it stored. It also takes a written reason, and a
`tainted` text does not compile. `Core\Html::parse` reads any document onto a `Core\Xml\Node` tree
and never fails.

`Core\Html::attributes` writes a map of attributes for a tag. Every value is escaped and quoted, and
an unsafe URL is left out. `Core\Html::mergeAttributes` merges several maps. A later value replaces
an earlier one, and `class` and `style` are joined.

```nvs
<?nvs
tainted string $name = '<script>alert(1)</script>';
string $bio = '<p>likes <b>tea</b></p><img src=x onerror=alert(1)>';
Core\Html\Markup $badge = html`<span class="badge">new</span>`;
Core\Html\Markup $line = html`<p>{$name} {$badge}</p>`;
Core\Html\Markup $safe = Core\Html::sanitize($bio);
echo $line + $safe, "\n";
echo Core\Html::join([$badge, $badge], html`, `), "\n";
echo Core\Html::toSource($badge, 'logging the fragment'), "\n";
var $attrs = Core\Html::mergeAttributes(['class' => 'btn', 'disabled' => true], ['class' => 'wide', 'disabled' => false]);
echo html`<button <?= Core\Html::attributes($attrs) ?>>Save</button>`, "\n";
echo html`<a <?= Core\Html::attributes(['href' => 'javascript:alert(1)', 'title' => 'A "quote"']) ?>>link</a>`, "\n";
```
```output
<p>&lt;script&gt;alert(1)&lt;/script&gt; <span class="badge">new</span></p><p>likes <b>tea</b></p><img src="x">
<span class="badge">new</span>, <span class="badge">new</span>
<span class="badge">new</span>
<button class="btn wide">Save</button>
<a title="A &quot;quote&quot;">link</a>
```
