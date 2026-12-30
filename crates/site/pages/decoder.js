// Unpacks map tiles away from the thread that draws. A worker has to start
// from a script, so this one is not Rust.
import start, { decode } from "./page.js";

const ready = start();
// An error event tells the page to do without. A rejection wouldn't reach it.
ready.catch(reportError);
self.onmessage = async ({ data }) => {
  try {
    await ready;
  } catch (error) {
    reportError(error);
    return;
  }
  let tile = new Uint8Array();
  try {
    tile = decode(data);
  } catch (error) {
    console.warn("A map tile could not be read", error);
  }
  self.postMessage(tile, [tile.buffer]);
};
