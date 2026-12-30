// The Cloudflare Worker of many.town. It keeps nothing itself:
//
//   any host, /rolling.fsdmap, /tiles-v1-….zst, …   the map packs of our `maps` release. GitHub
//       serves byte ranges of them but no CORS headers, so a web page can't read them directly
//   zurich.many.town                                  many.town/zurich/, and the site's other files
const SITE = "https://many.town";
const RELEASE = "https://github.com/denysvitali/many-town/releases/download/maps";
const PACK = /^\/(?:[a-z0-9-]+\.fsdmap|snapshot-[0-9a-f]{20}\.pb|(?:tiles-v1-[0-9a-f]{64}|regions-v1-[0-9a-f]{20})-\d+\.zst)$/;
const TOWN = /^([a-z0-9-]+)\.many\.town$/;
// GitHub signs its addresses for longer than this.
const KEEP = 10 * 60 * 1000;

const CORS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, HEAD, OPTIONS",
  "Access-Control-Allow-Headers": "Range",
  "Access-Control-Expose-Headers": "Content-Range, Content-Length, ETag",
  "Access-Control-Max-Age": "86400",
};
const refuse = (status, text) => new Response(text, { status, headers: CORS });

export function handler(ask = fetch, now = Date.now) {
  /** Where GitHub keeps a pack, so that not every range asks github.com first. */
  const signed = new Map();

  async function locate(path) {
    const known = signed.get(path);
    if (known && known.until > now()) return known.url;
    signed.delete(path);
    const reply = await ask(RELEASE + path, { redirect: "manual" });
    await reply.body?.cancel();
    const url = reply.headers.get("location");
    if (reply.status === 404) return null;
    if (!url || !new URL(url).hostname.endsWith(".githubusercontent.com")) throw Error(`GitHub: ${reply.status}`);
    // The channel moves with each map. Everything else is named by its content.
    if (!path.endsWith(".fsdmap")) signed.set(path, { url, until: now() + KEEP });
    return url;
  }

  async function pack(request, path) {
    if (request.method === "OPTIONS") return new Response(null, { status: 204, headers: CORS });
    if (request.method !== "GET" && request.method !== "HEAD") return refuse(405, "Only GET");
    const range = request.headers.get("range");
    // GitHub answers other forms with errors.
    if (range && !/^bytes=\d+-\d+$/.test(range)) return refuse(416, "Only bytes=first-last");
    let reply;
    for (let attempt = 0; attempt < 2; attempt++) {
      const url = await locate(path);
      if (!url) return refuse(404, "No such pack");
      reply = await ask(url, { method: request.method, headers: { "Accept-Encoding": "identity", ...(range && { Range: range }) } });
      if (reply.status !== 403 && reply.status !== 404) break;
      // The address ran out early, or the file was replaced.
      signed.delete(path);
    }
    // Never a whole pack to someone who asked for a part.
    if (!reply.ok || (range && reply.status !== 206)) {
      await reply.body?.cancel();
      return refuse(reply.status === 416 ? 416 : 502, "GitHub didn't deliver");
    }
    const headers = new Headers(CORS);
    headers.set("Content-Type", "application/octet-stream");
    headers.set("Cache-Control", path.endsWith(".fsdmap") ? "public, max-age=60" : "public, max-age=31536000, immutable");
    for (const name of ["Content-Length", "Content-Range", "ETag"]) {
      const value = reply.headers.get(name);
      if (value) headers.set(name, value);
    }
    return new Response(request.method === "HEAD" ? null : reply.body, { status: reply.status, headers });
  }

  async function town(request, name, { pathname, search }) {
    if (request.method !== "GET" && request.method !== "HEAD") return new Response("Only GET", { status: 405 });
    const home = pathname === "/";
    // Nothing of the visitor goes along but what a cache needs.
    const headers = {};
    for (const key of ["range", "if-none-match", "if-modified-since"]) {
      if (request.headers.has(key)) headers[key] = request.headers.get(key);
    }
    const reply = await ask(`${SITE}${home ? `/${name}/` : pathname}${search}`, { method: request.method, headers });
    // No such town: rather the whole map than an error.
    if (home && reply.status === 404) return Response.redirect(`${SITE}/`, 302);
    return reply;
  }

  return async (request) => {
    const url = new URL(request.url);
    try {
      if (PACK.test(url.pathname)) return await pack(request, url.pathname);
      const name = TOWN.exec(url.hostname)?.[1];
      return name ? await town(request, name, url) : refuse(404, "Not a map pack");
    } catch (error) {
      console.error(error);
      return refuse(502, "Try again");
    }
  };
}

const handle = handler((...args) => fetch(...args));
export default { fetch: (request) => handle(request) };
