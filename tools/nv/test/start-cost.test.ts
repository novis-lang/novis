import { expect, test } from "bun:test";
import { join } from "node:path";
import {
  floorLine,
  largeEntry,
  median,
  parse,
  phases,
  readFloor,
  render,
  sweepCommands,
  workLine,
} from "../cmd/start-cost.ts";

test("start-cost takes 25 runs by default, and --runs a whole number of 1 or more", () => {
  expect(parse([])).toEqual({ runs: 25, floor: false });
  expect(parse(["--runs", "5"])).toEqual({ runs: 5, floor: false });
  expect(parse(["--runs"])).toBe("--runs needs a number");
  expect(parse(["--runs", "0"])).toBe("--runs needs a whole number of 1 or more, not 0");
  expect(parse(["--runs", "2.5"])).toBe("--runs needs a whole number of 1 or more, not 2.5");
  expect(parse(["--cold"])).toBe("unknown argument --cold");
});

test("--floor takes --runs beside it, in either order", () => {
  expect(parse(["--floor"])).toEqual({ runs: 25, floor: true });
  expect(parse(["--floor", "--runs", "3"])).toEqual({ runs: 3, floor: true });
  expect(parse(["--runs", "3", "--floor"])).toEqual({ runs: 3, floor: true });
  expect(parse(["--floor", "--runs"])).toBe("--runs needs a number");
});

test("--large takes --runs beside it, and never --floor", () => {
  expect(parse(["--large"])).toEqual({ runs: 25, floor: false, large: true });
  expect(parse(["--runs", "3", "--large"])).toEqual({ runs: 3, floor: false, large: true });
  expect(parse(["--large", "--floor"])).toBe("--floor and --large are two measurements; name one");
});

test("the large entry autoloads each copy and names each copy's Hub", () => {
  const text = largeEntry(3);
  expect(text.startsWith("<?nvs\n")).toBe(true);
  expect(text).toContain("autoload('./Shop3', { prefix: 'Shop3', code: true, routes: true, commands: true });");
  expect(text).toContain("$sum = $sum + Shop2\\Hub::reach();");
  expect(text).not.toContain("Shop4");
  expect(text.endsWith('echo "ready\\n";\n')).toBe(true);
});

test("the floor line runs both binaries in each round, and its output reads back by binary", () => {
  const line = floorLine("/var/tmp/t/release", 4);
  expect(line).toContain("$(seq 4)");
  expect(line).toContain("/var/tmp/t/release/nvs --version");
  expect(line).toContain("/var/tmp/t/release/nvs-serve-probe --help");
  const table = readFloor(
    "size nvs 1000\nsize nvs-serve-probe 10\nrun nvs 2000000 300 1\nrun nvs-serve-probe 1000000 90 0\nnoise\nrun nvs 4000000 310 0\n",
  );
  expect(table.get("nvs")).toEqual({ bytes: 1000, ms: [2, 4], minor: [300, 310], major: [1, 0] });
  expect(table.get("nvs-serve-probe")?.minor).toEqual([90]);
  expect(readFloor("").size).toBe(0);
});

test("the median of an even count is the mean of its two middle values", () => {
  expect(median([3, 1, 2])).toBe(2);
  expect(median([4, 1, 3, 2])).toBe(2.5);
  expect(median([])).toBeNaN();
});

test("a phases line reads into a table by phase, and each row gives its share of the allocations", () => {
  const stderr = "compile: tokens=2\r\nphases: configuration.allocations=25 configuration.read=0 core.allocations=75 core.read=1\n";
  const table = phases(stderr);
  expect([...table.keys()]).toEqual(["configuration", "core"]);
  expect(table.get("core")?.get("read")).toBe(1);
  const rows = render(table);
  expect(rows[0]).toContain("share");
  expect(rows[1]).toMatch(/^configuration\s+25\b.*25\.0%$/);
  expect(rows[2]).toMatch(/^core\s+75\b.*75\.0%$/);
  expect(phases("compile: tokens=2\n").size).toBe(0);
});

test("the sweep writes under out/ alone, and its counts are the work: line", () => {
  const dir = join("p", "prog");
  const commands = sweepCommands(dir);
  expect(commands.map(([name]) => name)).toContain("code outline");
  const written = commands.flatMap(([, argv]) => argv.filter((arg) => arg.startsWith(dir)));
  expect(written).toEqual([join(dir, "out", "exe"), join(dir, "out", "doc")]);
  expect(workLine("compile: x=1\r\nwork: read=2 parsed=3\n")).toBe("read=2 parsed=3");
  expect(workLine("nothing\n")).toBe("(no work: line)");
});
