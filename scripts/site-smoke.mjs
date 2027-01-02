// Opens the built site in headless Chrome before it is deployed:
//
//   node scripts/site-smoke.mjs dist
//
// Each page must start without an uncaught error or a missing file of ours.
// Whether the live map answers is not up to this build, so that only warns.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, resolve, sep } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const TYPES = {
  ".css": "text/css", ".html": "text/html; charset=utf-8", ".jpg": "image/jpeg", ".js": "text/javascript", ".json": "application/json",
  ".png": "image/png", ".svg": "image/svg+xml", ".wasm": "application/wasm", ".webp": "image/webp", ".woff2": "font/woff2",
};

/** `run` repeats, since a page may still be starting, until `ready` is true. `live` needs other servers too. */
const PAGES = [
  { path: "/", does: "the globe turns", run: `document.getElementById("earth").scrollIntoView()`, ready: `document.querySelector("#earth.ready")` },
  {
    path: "/objects/", does: "the catalogue searches",
    run: `{ const find = document.getElementById("find"); find.value = "no such object"; find.dispatchEvent(new Event("input", { bubbles: true })); }`,
    ready: `!document.querySelector("#cards article")`,
  },
  { path: "/zurich/", does: "the map starts", ready: `document.querySelector("#stage canvas")`, live: `document.body.classList.contains("shown")` },
];

const dist = resolve(process.argv[2] ?? "dist");
const server = createServer((request, response) => {
  const path = decodeURIComponent(new URL(request.url, "http://site").pathname);
  const file = join(dist, path.endsWith("/") ? `${path}index.html` : path);
  try {
    if (!file.startsWith(dist + sep)) throw Error("outside the site");
    const body = readFileSync(file);
    response.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const site = `http://127.0.0.1:${server.address().port}`;

const profile = mkdtempSync(join(tmpdir(), "site-smoke-"));
const chrome = spawn(process.env.CHROME ?? "google-chrome", [
  "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1280,800",
  // Runners have no graphics card.
  "--use-angle=swiftshader", "--enable-unsafe-swiftshader", ...(process.env.CHROME_FLAGS?.split(" ") ?? []), "about:blank",
], { stdio: ["ignore", "ignore", "pipe"] });

/** The address that Chrome prints once it listens. */
const address = new Promise((done, fail) => {
  let said = "";
  chrome.stderr.on("data", (part) => {
    said += part;
    const found = /DevTools listening on (ws:\S+)/.exec(said);
    if (found) done(found[1]);
  });
  chrome.on("error", fail);
  chrome.on("exit", (code) => fail(Error(`Chrome stopped with ${code}\n${said}`)));
  setTimeout(() => fail(Error(`Chrome didn't start\n${said}`)), 30_000).unref();
});

async function open() {
  const port = new URL(await address).port;
  const tab = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: "PUT" })).json();
  const socket = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((done, fail) => { socket.onopen = done; socket.onerror = () => fail(Error("no connection to Chrome")); });
  const waiting = new Map(), problems = [];
  let count = 0;
  socket.onmessage = ({ data }) => {
    const { id, result, error, method, params } = JSON.parse(data);
    if (id) {
      const { done, fail } = waiting.get(id);
      waiting.delete(id);
      return error ? fail(Error(error.message)) : done(result);
    }
    if (method === "Runtime.exceptionThrown") {
      const { text, exception } = params.exceptionDetails;
      problems.push(exception?.description ?? text);
    }
    if (method === "Network.responseReceived" && params.response.url.startsWith(site) && params.response.status >= 400) {
      problems.push(`${params.response.status} for ${params.response.url.slice(site.length)}`);
    }
  };
  const send = (method, params = {}) => new Promise((done, fail) => {
    waiting.set(++count, { done, fail });
    socket.send(JSON.stringify({ id: count, method, params }));
  });
  const is = async (test) => (await send("Runtime.evaluate", { expression: `Boolean(${test})` })).result?.value === true;
  const until = async (test, seconds, run) => {
    for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(250)) {
      if (run) await send("Runtime.evaluate", { expression: run });
      if (await is(test)) return true;
    }
    return false;
  };
  for (const domain of ["Runtime", "Network", "Page"]) await send(`${domain}.enable`);
  return { send, until, problems, close: () => socket.close() };
}

let failed = false;
async function visit({ path, does, run, ready, live }) {
  const tab = await open();
  await tab.send("Page.navigate", { url: site + path });
  const loaded = await tab.until(`location.pathname === ${JSON.stringify(path)} && document.readyState === "complete"`, 30);
  const works = loaded && await tab.until(ready, 45, run);
  const answers = !works || !live || await tab.until(live, 45);
  if (!works) tab.problems.unshift(loaded ? `never got to where ${does}` : "didn't load");
  tab.close();
  if (tab.problems.length) {
    failed = true;
    console.log(`::error title=${path}::${tab.problems.join(" | ").replaceAll("\n", " ")}`);
  } else if (!answers) {
    console.log(`::warning title=${path}::The map started but showed nothing within 45 s. Is the live map up?`);
  } else {
    console.log(`${path}: ${does}`);
  }
}

try {
  for (const page of PAGES) await visit(page);
} finally {
  chrome.removeAllListeners("exit");
  const gone = new Promise((done) => chrome.once("exit", done));
  chrome.kill();
  await gone;
  server.close();
  server.closeAllConnections();
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
}
process.exitCode = failed ? 1 : 0;
