import { describe, expect, test } from "bun:test";
import { noiseLabel, parse, servedEdit, withoutSchedules } from "../cmd/serve-mem.ts";

const PAGE = "    public static function policyPage(): void\n    {\n        App::html(PolicyPage::page());\n    }\n";

describe("serve-mem's served and after-idle phases", () => {
  test("a comment edit adds one line on odd edits and the header on every edit", () => {
    const odd = servedEdit(PAGE, "comment", 3);
    const even = servedEdit(PAGE, "comment", 4);
    expect(odd).toContain("        // serve-mem edit 3\n        Response::setHeader('x-serve-mem', '3');\n        App::html(");
    expect(even).not.toContain("//");
    expect(odd.split("\n").length).toBe(even.split("\n").length + 1);
    expect(servedEdit(PAGE, "body", 3)).not.toContain("//");
  });

  test("the options that need another option say so", () => {
    expect(parse(["--copies", "16", "--edit", "comment", "--served", "10", "--reload-on-save", "--max-served", "200"])).toMatchObject({
      served: 10,
      reloadOnSave: true,
      maxServed: 200,
      edit: "comment",
    });
    expect(parse(["--copies", "16", "--after-idle", "3", "--max-first", "400"])).toMatchObject({ afterIdle: 3, maxFirst: 400 });
    expect(parse(["--served", "10", "--edit", "comment"])).toContain("--copies");
    expect(parse(["--copies", "16", "--served", "10"])).toContain("--edit body or --edit comment");
    expect(parse(["--copies", "16", "--reloads", "3", "--served", "2", "--edit", "body"])).toContain("other phases");
    expect(parse(["--copies", "16", "--reloads", "3", "--edit", "comment"])).toContain("--edit comment needs --served");
    expect(parse(["--copies", "16", "--after-idle", "1", "--reload-on-save"])).toContain("--reload-on-save needs --served");
    expect(parse(["--copies", "16", "--served", "1", "--edit", "body", "--max-first", "1"])).toContain("--max-first needs --after-idle");
  });

  test("an attempt is noisy when its two yardsticks differ by more than a quarter", () => {
    expect(noiseLabel(100, 124)).toBe("steady");
    expect(noiseLabel(100, 126)).toBe("noisy");
  });

  test("the scheduled jobs are left out of the configuration", () => {
    const toml = '[server]\nworkers = 2\n\n[[schedule]]\ncron = "* * * * *"\nscript = "jobs/a.nvs"\n\n[log]\nlevel = "info"\n';
    expect(withoutSchedules(toml)).toBe('[server]\nworkers = 2\n\n[log]\nlevel = "info"\n');
  });
});
