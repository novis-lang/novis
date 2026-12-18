---
summary: the typed assertions a `#[Test]` method calls, built into the language
keywords: assertion, assertEquals, assertThrows, assertFalse, assertNotNull, assertNotSame, assertNotEquals, assertGreaterThan, assertGreaterThanOrEqual, assertLessThan, assertLessThanOrEqual, assertContainsText, assertNotContainsText, assertHasText, assertNoText, unit test, #[Test], #[Core\Test], Core\Test\Failure, nvs test, test failure, expected exception, ledger, fixed clock
---

`Core\Test` is the assertion surface: every member is `static`, takes the subject **first**
(`assertEquals($actual, $expected)`), and is generic, so comparing an
`int` with a `string` is a compile error rather than a failed test. A failed assertion throws
`Core\Test\Failure`, an ordinary `Throwable` a `catch` may take — but the runner keeps its own ledger of
what held and what failed, and a `catch` does not erase an entry; `expectFailure` is the one member that
discharges one. A test is a `public`, non-`static` method returning `void` and marked `#[Core\Test]` (or
`#[Test]` after `use Core\Test;`), run by `nvs test`; a test that asserts nothing fails. Marking, fixtures,
data rows and the runner's report belong to [testing](#lang-testing).

`assertFalse`, `assertNotNull`, `assertNotSame` and `assertNotEquals` check the opposite of `assertTrue`,
`assertNull`, `assertSame` and `assertEquals`. `assertGreaterThan`, `assertGreaterThanOrEqual`,
`assertLessThan` and `assertLessThanOrEqual` compare two values as `>`, `>=`, `<` and `<=` do.
`assertContainsText` and `assertNotContainsText` search a string for another string. `assertHasText`
passes when a string has a visible character, and `assertNoText` passes when it has none. The
message of a failed check shows the values. For an object, it shows the name of the class.

A test can also run your whole program. `request` sends one HTTP request to it and returns the
response. `run` runs it as a command and returns the exit code and the output. Both open no network
connection and start no process. `logs` returns the log records the test wrote, and `sentMail`
returns the mail it sent. Under `nvs test`, `Core\Mail::send` keeps each message and sends nothing.
`answerMail` makes the next send fail with a reply from the mail server, such as
`451 4.7.1 Try again later`, so you can test how your code handles a failed send. Under `nvs test`,
`Core\Queue::push` also stores nothing, and `pushedJobs` returns each job the test pushed.

`answerProcess` gives a command a fake output and exit code. After the first call,
`Core\Process::run` and `Core\Process::spawn` start no program in that test. A command with no
fake result throws an error. `sentCli` returns each command the program ran, with its arguments.

```nvs test
<?nvs
final class Cart
{
    private array<int> $prices = [];

    public function add(int $price): void
    {
        if ($price < 0) {
            throw new LogicError('a price is never negative');
        }
        $this->prices = Core\Arr::append($this->prices, $price);
    }

    public function total(): int
    {
        return Core\Arr::sum($this->prices) as int;
    }

    public function lines(): array<int>
    {
        return $this->prices;
    }
}

final class CartTest
{
    #[Core\Test]
    public function sumsWhatWasAdded(): void
    {
        var $cart = new Cart();
        $cart->add(3);
        $cart->add(4);
        Core\Test::assertSame($cart->total(), 7);
        Core\Test::assertCount($cart->lines(), 2, { message: 'two lines were added' });
    }

    #[Core\Test]
    public function refusesANegativePrice(): void
    {
        var $cart = new Cart();
        Core\Test::assertThrows(fn(): void => { $cart->add(-1); }, LogicError::class);
        Core\Test::assertTrue($cart->total() == 0);
    }
}
```
```output
  CartTest
    ✓ sumsWhatWasAdded
    ✓ refusesANegativePrice
  0 failed, 2 passed
```
