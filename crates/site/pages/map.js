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
  const view = document.querySelector(".view:not([hidden])");
  if (view && link === view.querySelector(".location").hash) {
    const still = find("still");
    still.style.objectPosition = view.querySelector(".landmark")?.style.left || "center";
    still.src = view.querySelector("img").src;
  }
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
// Keep the camera link and the loading picture in sync with the chosen city.
const portrait = matchMedia("(orientation: portrait)");
for (const button of document.querySelectorAll(".choices button")) {
  const view = find(button.getAttribute("aria-controls"));
  const place = view.querySelector(".location"), wide = place.hash;
  function aim() {
    place.href = portrait.matches ? place.dataset.portrait : wide;
    if (!view.hidden) find("enter").href = place.hash;
  }
  button.onclick = () => {
    document.querySelector(".view:not([hidden])").hidden = true;
    document.querySelector('.choices [aria-pressed="true"]').setAttribute("aria-pressed", "false");
    view.hidden = false;
    button.setAttribute("aria-pressed", "true");
    aim();
  };
  portrait.addEventListener("change", aim);
  aim();
}

// A link to a place on the map. The page of a town is all map.
function linked() {
  if (isPlace(location.hash)) explore(location.hash);
  else if (state.contains("exploring") && find("world")) location.reload();
}
addEventListener("hashchange", linked);
if (isPlace(location.hash)) linked();
else if (state.contains("town")) explore();

// The overview works before loading the 3D viewer.
if (find("world")) {
  const search = find("city-search"), list = find("cities"), reset = find("reset");
  if (!state.contains("exploring")) {
    const nearby = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) return;
      nearby.disconnect();
      Promise.all([import(folder + "globe.js"), find("earth-image").decode()])
        .then(async ([globe]) => { await globe.default(); globe.startGlobe(); })
        .catch(error => console.warn("Using the flat world map", error));
    }, { rootMargin: "240px" });
    nearby.observe(find("earth"));
  }
  const selection = find("selection"), missing = find("missing");
  const fold = (text) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
  function filter(group) {
    const query = fold(search.value.trim());
    selection.hidden = true;
    for (const link of list.children) {
      link.hidden = group != null ? link.dataset.group !== group : !fold(link.textContent).includes(query);
    }
    list.scrollTop = 0;
    list.hidden = !list.querySelector("a:not([hidden])");
    reset.hidden = !query && group == null;
    missing.hidden = !list.hidden;
    missing.textContent = group === "" ? "No 3D city here yet." : "No matching city. Is yours missing?";
  }
  search.oninput = () => filter();
  reset.onclick = () => { search.value = ""; filter(); };
  for (const pin of document.querySelectorAll(".pin")) pin.onclick = () => {
    search.value = "";
    filter(pin.dataset.group);
    list.querySelector("a:not([hidden])").focus();
  };
  find("satellite").onclick = (event) => {
    search.value = "";
    filter("");
    if (event.detail) {
      const rect = find("earth").getBoundingClientRect();
      selection.style.left = (event.clientX - rect.left) / rect.width * 100 + "%";
      selection.style.top = (event.clientY - rect.top) / rect.height * 100 + "%";
      selection.hidden = false;
    }
    document.querySelector(".add-city").scrollIntoView({ block: "nearest" });
  };
}
