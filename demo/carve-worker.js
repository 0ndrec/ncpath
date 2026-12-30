// Takes the material away (carve.js) off the page's thread. The page sends
// `{ type: 'start', bodies, path, nodes }` once, then `{ type: 'to', pose }` as the
// tool goes; back come the surfaces that changed, how far it is, and the rapid
// moves found to go through material.
import { Carving } from './carve.js';

const SLICE = 25; // ms of cutting before new messages are heard
const SHOW = 200; // ms between pictures on a long way

let carving = null;
let target = 0;
let running = false;
let shown = 0; // when surfaces were last sent
let told = 0; // how many of `carving.crossed` were sent

const turn = () => new Promise((resolve) => {
  const { port1, port2 } = new MessageChannel();
  port1.onmessage = () => {
    port1.close();
    resolve();
  };
  port2.postMessage(null);
});

async function run() {
  if (running) return;
  running = true;
  for (let there = false; !there;) {
    const to = target;
    there = carving.go(to, SLICE);
    const now = performance.now();
    const message = { type: 'at', there: there && to === target, done: carving.done, total: carving.total, looked: carving.looked, crossed: carving.crossed.slice(told), chunks: [] };
    told = carving.crossed.length;
    if (there || now - shown > SHOW) {
      message.chunks = carving.meshes();
      shown = performance.now();
    }
    postMessage(message, message.chunks.flatMap((c) => [c.position.buffer, c.normal.buffer, c.cut.buffer, c.index.buffer]));
    if (!there) await turn();
    there &&= to === target;
  }
  running = false;
}

onmessage = ({ data }) => {
  try {
    if (data.type === 'start') {
      carving = new Carving(data.bodies, data.path);
      told = 0;
      postMessage({ type: 'ready', cell: carving.h, thin: carving.thin.map((i) => data.path.numbers[i]) });
    } else {
      target = data.pose;
      run().catch(fail);
    }
  } catch (e) {
    fail(e);
  }
};

const fail = (e) => postMessage({ type: 'failed', message: e.message });
