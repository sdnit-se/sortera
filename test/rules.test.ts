import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

const source = readdirSync("src").map((file) => ({ file, text: readFileSync(`src/${file}`, "utf8") }));
const none = (pattern: RegExp, why: string) => {
  for (const { file, text } of source) {
    const found = text.split("\n").find((line) => pattern.test(line));
    assert.equal(found, undefined, `${file}: ${why}`);
  }
};

test("the source cannot change, send or delete mail", () => {
  none(/\/(send|drafts|trash|untrash|modify|batchModify|batchDelete|import|labels)\b/, "a Gmail write path");
  none(/HttpClientRequest\.(post|put|patch|del|make)\b|\.(post|put|patch|del)\(/, "a request that is not a read");
});

test("the source has no comments and switches no check off", () => {
  none(/(^|[^:"'`\\])\/\/|\/\*/, "a comment");
  none(/oxlint-disable|eslint-disable|@ts-ignore|@ts-expect-error|@ts-nocheck|\bas any\b|: any\b/, "a check switched off");
});
