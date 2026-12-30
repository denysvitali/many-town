// Starts the map in map.html. Shown before any WebAssembly is there, so this part is not Rust.
const find = (id) => document.getElementById(id);
const [state, bar, where, stage, loading] = [document.body.classList, find("progress"), find("where"), find("stage"), find("loading")];
const { maps, wasm: size, start: usual } = document.body.dataset;
const folder = new URL(".", import.meta.url).href;

async function load(link) {
  where.textContent = "Loading the map…";
  const [page, wasm] = await Promise.all([import(folder + "page.js"), fetch(folder + "page_bg.wasm")]);
  if (!wasm.ok) throw Error(`${wasm.url}: ${wasm.status}`);
  let seen = 0;
  const counted = wasm.body.pipeThrough(new TransformStream({
    transform(part, out) {
      seen += part.length;
      bar.value = (0.45 * seen) / size;
      out.enqueue(part);
    },
  }));
  await page.default({ module_or_path: new Response(counted, { headers: { "content-type": "application/wasm" } }) });
  await page.start(page.Explorer, folder, maps, wanted ?? link);
  return page;
}

let map, wanted;
/** Goes there, loading the map first if need be. */
function show(link) {
  wanted = link;
  if (map) return map.then((page) => page.go(wanted));
  map = load(link).catch((error) => {
    state.remove("exploring", "shown", "live");
    state.add("failed");
    where.textContent = "The map can't run in this browser.";
    throw error;
  });
}

/** Puts the map into an element. */
function move(home) {
  if (stage.parentElement === home) return;
  home.append(stage, loading);
  // It draws as large as it now is.
  dispatchEvent(new Event("resize"));
}

/** The whole window for the map, at that place or where it is. */
function explore(link) {
  if (state.contains("failed")) return;
  state.remove("live");
  state.add("exploring");
  move(document.body);
  scrollTo(0, 0);
  if (link || !map) show(link ?? usual);
}

const isPlace = (link) => /^#-?\d/.test(link);
// A tile of the gallery comes alive where it is. A thumb needs the whole window.
const small = matchMedia("(pointer:coarse),(max-width:700px)");
for (const tile of document.querySelectorAll(".tile")) tile.querySelector("a").onclick = (event) => {
  if (event.ctrlKey || event.metaKey || event.shiftKey || small.matches || state.contains("failed")) return;
  event.preventDefault();
  document.querySelector(".tile.on")?.classList.remove("on");
  tile.classList.add("on");
  state.add("live");
  move(tile);
  show(event.currentTarget.hash);
};
for (const button of document.querySelectorAll(".tile .whole")) button.onclick = () => explore();
for (const button of document.querySelectorAll(".explore")) button.onclick = () => explore();

// A link to a place on the map. The page of a town is all map.
const linked = () => isPlace(location.hash) && explore(location.hash);
addEventListener("hashchange", linked);
if (isPlace(location.hash)) linked();
else if (state.contains("town")) explore();
