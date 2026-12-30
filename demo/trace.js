// Which part of the path is drawn, for a tool at pose `k`. No DOM here, so
// that test-carve.mjs runs it in Node.

/** How long the trail behind the tool is, in sizes of the path. */
export const TRAIL = 0.5;

/**
 * The poses drawn strongly (`solid`) and faintly (`faint`), each `[from, to]`
 * or null, and which end of the step the tool is in is drawn up to it
 * (`live`: 'from' the pose behind, 'to' the one ahead, or null).
 * `count` poses in all, `trail` the first pose of the trail, `operation` the
 * first and last pose of the operation the tool is in.
 */
export function traced(mode, k, { count, trail = 0, operation = [0, count - 1] }) {
  const end = count - 1;
  switch (mode) {
    case 'behind': return { solid: [0, k], faint: null, live: 'from' };
    case 'trail': return { solid: [trail, k], faint: null, live: 'from' };
    case 'ahead': return { solid: k < end ? [k + 1, end] : null, faint: null, live: 'to' };
    case 'operation': return { solid: [operation[0], k], faint: operation, live: 'from' };
    case 'none': return { solid: null, faint: null, live: null };
    default: return { solid: [0, k], faint: [0, end], live: 'from' };
  }
}

/** The first index of ascending `values` (up to `end`) that is `v` or more. */
export function lowerBound(values, v, end = values.length) {
  let lo = 0;
  while (lo < end) {
    const mid = (lo + end) >> 1;
    if (values[mid] < v) lo = mid + 1;
    else end = mid;
  }
  return lo;
}
