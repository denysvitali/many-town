// node --test worker/
import assert from "node:assert/strict";
import test from "node:test";
import { handler } from "./worker.js";

const PACK = `/tiles-v1-${"a".repeat(64)}-0.zst`;
const SIGNED = "https://release-assets.githubusercontent.com/1?sig=x";
const moved = (to = SIGNED) => new Response(null, { status: 302, headers: { location: to } });
const part = () => new Response("abcd", { status: 206, headers: { "content-range": "bytes 10-13/99" } });

/** A Worker whose requests get these answers, in order, and what it asked for. */
function worker(...answers) {
  const asked = [];
  let time = 0;
  const handle = handler(async (url, init = {}) => {
    asked.push({ url, headers: new Headers(init.headers) });
    return answers.shift() ?? assert.fail(`asked for ${url}`);
  }, () => time);
  const get = (url, headers = {}, method = "GET") => handle(new Request(url, { method, headers }));
  return { get, asked, wait: (ms) => (time += ms) };
}
const range = { range: "bytes=10-13" };

test("passes a part of a pack on, readable by every page", async () => {
  const { get, asked, wait } = worker(moved(), part(), part(), moved(), part());
  for (let i = 0; i < 2; i++) {
    const reply = await get(`https://w.dev${PACK}`, range);
    assert.equal(reply.status, 206);
    assert.equal(await reply.text(), "abcd");
    assert.equal(reply.headers.get("access-control-allow-origin"), "*");
    assert.equal(reply.headers.get("content-range"), "bytes 10-13/99");
    assert.match(reply.headers.get("cache-control"), /immutable/);
  }
  // GitHub was asked only once where it lies, until that gets old.
  assert.equal(asked.length, 3);
  assert.equal(asked[0].url, `https://github.com/many-town/many-town/releases/download/maps${PACK}`);
  assert.equal(asked[2].headers.get("range"), "bytes=10-13");
  wait(11 * 60 * 1000);
  await get(`https://w.dev${PACK}`, range);
  assert.equal(asked.length, 5);
});

test("asks each time where the channel lies", async () => {
  const { get } = worker(moved(), new Response("1"), moved(), new Response("2"));
  for (const text of ["1", "2"]) {
    const reply = await get("https://w.dev/rolling.fsdmap");
    assert.equal(await reply.text(), text);
    assert.equal(reply.headers.get("cache-control"), "public, max-age=60");
  }
});

test("asks again when an address ran out", async () => {
  const { get } = worker(moved(), new Response("", { status: 403 }), moved(), part());
  assert.equal((await get(`https://w.dev${PACK}`, range)).status, 206);
});

test("never sends a whole pack for a part, nor follows GitHub elsewhere", async () => {
  assert.equal((await worker(moved(), new Response("all")).get(`https://w.dev${PACK}`, range)).status, 502);
  assert.equal((await worker(moved("https://evil.example/githubusercontent.com")).get(`https://w.dev${PACK}`)).status, 502);
  assert.equal((await worker(new Response("", { status: 404 })).get(`https://w.dev${PACK}`)).status, 404);
});

test("serves map packs only", async () => {
  const { get } = worker();
  for (const path of ["/", "/site.tar", "/towns.json", "/a/rolling.fsdmap", `${PACK}x`]) {
    assert.equal((await get(`https://w.dev${path}`)).status, 404, path);
  }
  assert.equal((await get(`https://w.dev${PACK}`, { range: "bytes=-5" })).status, 416);
  assert.equal((await get(`https://w.dev${PACK}`, {}, "POST")).status, 405);
  assert.equal((await get(`https://w.dev${PACK}`, {}, "OPTIONS")).status, 204);
});

test("a town's address shows its page and the site's files", async () => {
  const { get, asked } = worker(new Response("page"), new Response("css"));
  assert.equal(await (await get("https://zurich.many.town/", { cookie: "secret" })).text(), "page");
  assert.equal(await (await get("https://zurich.many.town/a-1/index.css")).text(), "css");
  assert.deepEqual(asked.map((a) => a.url), ["https://many.town/zurich/", "https://many.town/a-1/index.css"]);
  assert.equal(asked[0].headers.get("cookie"), null);
});

test("an unknown town leads home", async () => {
  const reply = await worker(new Response("", { status: 404 })).get("https://atlantis.many.town/");
  assert.equal(reply.status, 302);
  assert.equal(reply.headers.get("location"), "https://many.town/");
});
