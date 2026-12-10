import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { Schema } from "effect";

const Budget = Schema.Struct({
  src: Schema.Struct({ lines: Schema.Number, files: Schema.Number, fileLines: Schema.Number }),
  tools: Schema.Struct({ lines: Schema.Number }),
  dependencies: Schema.Number,
});
const Package = Schema.Struct({ dependencies: Schema.Record(Schema.String, Schema.String) });
const parse = <A>(schema: Schema.Codec<A, unknown>, json: string) =>
  Schema.decodeUnknownSync(schema)(JSON.parse(json));

const sizes = (folder: string) =>
  readdirSync(folder)
    .filter((file) => file.endsWith(".ts"))
    .map((file) => readFileSync(`${folder}/${file}`, "utf8").split("\n").length - 1);
const sum = (numbers: ReadonlyArray<number>) => numbers.reduce((total, next) => total + next, 0);
const ceilings = (budget: typeof Budget.Type) => [
  budget.src.lines,
  budget.src.files,
  budget.src.fileLines,
  budget.tools.lines,
  budget.dependencies,
];

const now = ceilings(parse(Budget, readFileSync("budget.json", "utf8")));
const src = sizes("src");
const actual = [
  sum(src),
  src.length,
  Math.max(...src),
  sum(sizes("tools")),
  Object.keys(parse(Package, readFileSync("package.json", "utf8")).dependencies).length,
];
const names = ["src lines", "src files", "largest src file", "tools lines", "dependencies"];

let before = now;
try {
  const main = execFileSync("git", ["show", "main:budget.json"], { stdio: ["ignore", "pipe", "ignore"] });
  before = ceilings(parse(Budget, main.toString()));
} catch {
  before = now;
}

let failed = false;
names.forEach((name, index) => {
  const [used = 0, ceiling = 0, was = 0] = [actual[index], now[index], before[index]];
  const verdict = used > ceiling ? "OVER" : ceiling > was ? `RAISED from ${was}` : "ok";
  failed ||= verdict !== "ok";
  console.log(`${name.padEnd(18)} ${String(used).padStart(5)} of ${String(ceiling).padStart(5)}  ${verdict}`);
});
process.exit(failed ? 1 : 0);
