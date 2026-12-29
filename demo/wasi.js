// A minimal WASI preview1 host for running ncpath.wasm in a browser.
//
// It provides exactly what the ncpath binary imports: arguments, stdin from a
// string, stdout and stderr captured as bytes, and one read-only preopened
// directory "/w" backed by an in-memory map of files. Anything else fails
// with a WASI error code instead of pretending to work.

const ERRNO = { SUCCESS: 0, ACCES: 2, BADF: 8, INVAL: 28, NOENT: 44, NOTCAPABLE: 76 };
const FILETYPE = { CHARACTER_DEVICE: 2, DIRECTORY: 3, REGULAR_FILE: 4 };
const PREOPEN = '/w';
const PREOPEN_FD = 3;

class Exit extends Error {
  constructor(code) {
    super(`exit ${code}`);
    this.code = code;
  }
}

/**
 * Runs a WASI command module once.
 * @param {WebAssembly.Module} module compiled ncpath.wasm
 * @param {string[]} args arguments after the program name
 * @param {{stdin?: string, files?: Record<string, string>, onStdout?: (bytes: Uint8Array) => void}} io
 *   stdin text, files visible under /w (keys are names inside /w), and who
 *   takes stdout as it is written (then `stdout` in the result is empty)
 * @returns {Promise<{code: number, stdout: string, stderr: string}>}
 */
export async function runWasi(module, args, { stdin = '', files = {}, onStdout } = {}) {
  const enc = new TextEncoder();
  const argv = ['ncpath', ...args].map((a) => enc.encode(a + '\0'));
  const input = { data: enc.encode(stdin), pos: 0 };
  const out = { 1: [], 2: [] };
  const fileData = new Map(Object.entries(files).map(([k, v]) => [k, enc.encode(v)]));
  const open = new Map(); // fd -> { data, pos }
  let nextFd = PREOPEN_FD + 1;
  let memory;

  const view = () => new DataView(memory.buffer);
  const bytes = () => new Uint8Array(memory.buffer);
  const str = (ptr, len) => new TextDecoder().decode(bytes().subarray(ptr, ptr + len));

  const iovs = (ptr, len) => {
    const v = view();
    const list = [];
    for (let i = 0; i < len; i++) {
      list.push([v.getUint32(ptr + i * 8, true), v.getUint32(ptr + i * 8 + 4, true)]);
    }
    return list;
  };

  const reader = (fd) => (fd === 0 ? input : open.get(fd));

  const wasi = {
    args_sizes_get(argcPtr, sizePtr) {
      view().setUint32(argcPtr, argv.length, true);
      view().setUint32(sizePtr, argv.reduce((n, a) => n + a.length, 0), true);
      return ERRNO.SUCCESS;
    },
    args_get(argvPtr, bufPtr) {
      let p = bufPtr;
      argv.forEach((a, i) => {
        view().setUint32(argvPtr + i * 4, p, true);
        bytes().set(a, p);
        p += a.length;
      });
      return ERRNO.SUCCESS;
    },
    environ_sizes_get(countPtr, sizePtr) {
      view().setUint32(countPtr, 0, true);
      view().setUint32(sizePtr, 0, true);
      return ERRNO.SUCCESS;
    },
    environ_get() {
      return ERRNO.SUCCESS;
    },
    fd_write(fd, ptr, len, writtenPtr) {
      if (!out[fd]) return ERRNO.BADF;
      let n = 0;
      for (const [buf, l] of iovs(ptr, len)) {
        const chunk = bytes().slice(buf, buf + l);
        if (fd === 1 && onStdout) onStdout(chunk);
        else out[fd].push(chunk);
        n += l;
      }
      view().setUint32(writtenPtr, n, true);
      return ERRNO.SUCCESS;
    },
    fd_read(fd, ptr, len, readPtr) {
      const f = reader(fd);
      if (!f) return ERRNO.BADF;
      let n = 0;
      for (const [buf, l] of iovs(ptr, len)) {
        const chunk = f.data.subarray(f.pos, f.pos + l);
        bytes().set(chunk, buf);
        f.pos += chunk.length;
        n += chunk.length;
        if (chunk.length < l) break;
      }
      view().setUint32(readPtr, n, true);
      return ERRNO.SUCCESS;
    },
    fd_close(fd) {
      return open.delete(fd) ? ERRNO.SUCCESS : ERRNO.BADF;
    },
    fd_sync() {
      return ERRNO.SUCCESS;
    },
    fd_fdstat_get(fd, ptr) {
      let type;
      if (fd <= 2) type = FILETYPE.CHARACTER_DEVICE;
      else if (fd === PREOPEN_FD) type = FILETYPE.DIRECTORY;
      else if (open.has(fd)) type = FILETYPE.REGULAR_FILE;
      else return ERRNO.BADF;
      const v = view();
      v.setUint8(ptr, type);
      v.setUint16(ptr + 2, 0, true);
      v.setBigUint64(ptr + 8, 0xffffffffffffffffn, true);
      v.setBigUint64(ptr + 16, 0xffffffffffffffffn, true);
      return ERRNO.SUCCESS;
    },
    fd_filestat_get(fd, ptr) {
      const f = fd > PREOPEN_FD ? open.get(fd) : null;
      if (fd > PREOPEN_FD && !f) return ERRNO.BADF;
      const v = view();
      for (let i = 0; i < 64; i += 8) v.setBigUint64(ptr + i, 0n, true);
      const type = f ? FILETYPE.REGULAR_FILE : fd === PREOPEN_FD ? FILETYPE.DIRECTORY : FILETYPE.CHARACTER_DEVICE;
      v.setUint8(ptr + 16, type);
      v.setBigUint64(ptr + 24, 1n, true);
      v.setBigUint64(ptr + 32, BigInt(f ? f.data.length : 0), true);
      return ERRNO.SUCCESS;
    },
    fd_prestat_get(fd, ptr) {
      if (fd !== PREOPEN_FD) return ERRNO.BADF;
      view().setUint8(ptr, 0);
      view().setUint32(ptr + 4, PREOPEN.length, true);
      return ERRNO.SUCCESS;
    },
    fd_prestat_dir_name(fd, ptr, len) {
      if (fd !== PREOPEN_FD) return ERRNO.BADF;
      bytes().set(new TextEncoder().encode(PREOPEN).subarray(0, len), ptr);
      return ERRNO.SUCCESS;
    },
    path_open(dirFd, _dirFlags, pathPtr, pathLen, oflags, _rights, _inheriting, _fdFlags, fdPtr) {
      if (dirFd !== PREOPEN_FD) return ERRNO.BADF;
      if (oflags !== 0) return ERRNO.NOTCAPABLE; // read-only: no create, truncate, directories
      const name = str(pathPtr, pathLen).replace(/^\.\//, '');
      const data = fileData.get(name);
      if (!data) return ERRNO.NOENT;
      const fd = nextFd++;
      open.set(fd, { data, pos: 0 });
      view().setUint32(fdPtr, fd, true);
      return ERRNO.SUCCESS;
    },
    path_rename() {
      return ERRNO.NOTCAPABLE;
    },
    path_unlink_file() {
      return ERRNO.NOTCAPABLE;
    },
    proc_exit(code) {
      throw new Exit(code);
    },
  };

  const instance = await WebAssembly.instantiate(module, { wasi_snapshot_preview1: wasi });
  memory = instance.exports.memory;
  let code = 0;
  try {
    instance.exports._start();
  } catch (e) {
    if (e instanceof Exit) code = e.code;
    else throw e;
  }
  const text = (chunks) => {
    const all = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0));
    let p = 0;
    for (const c of chunks) {
      all.set(c, p);
      p += c.length;
    }
    return new TextDecoder().decode(all);
  };
  return { code, stdout: text(out[1]), stderr: text(out[2]) };
}

export const WASI_DIR = PREOPEN;
