// The part of a long text that is in the G-code field. A field with a
// hundred thousand lines takes over a second to lay out, and again after each
// change, so a long program is shown some lines at a time; all of it is kept
// here and all of it runs. No DOM here, so that test-job.mjs runs it in Node.

const WHOLE = 4000; // lines of a program that is shown whole
const PART = 2000; // lines shown of a longer one

/** How many lines a text has. */
function lineCount(text) {
  let n = 1;
  for (let i = text.indexOf('\n'); i >= 0; i = text.indexOf('\n', i + 1)) n++;
  return n;
}

export class Excerpt {
  constructor(whole = WHOLE, part = PART) {
    this.whole = whole;
    this.part = part;
    this.set('');
  }

  /** Takes a new text and shows its beginning. Line ends become `\n`, as in a field. */
  set(text) {
    const t = text.replace(/\r\n?/g, '\n');
    this.cut(t, lineCount(t), 0);
  }

  /** Takes the text changed as a whole (`\n` line ends), and stays at the part shown. */
  change(text) {
    this.cut(text, lineCount(text), this.from);
  }

  cut(text, lines, from) {
    this.lines = lines;
    if (lines <= this.whole) {
      [this.before, this.shown, this.after, this.from, this.to] = ['', text, '', 0, lines];
      return;
    }
    this.from = Math.max(0, Math.min(from, lines - this.part));
    this.to = this.from + this.part;
    let start = 0;
    for (let k = 0; k < this.from; k++) start = text.indexOf('\n', start) + 1;
    let end = start;
    for (let k = this.from; k < this.to; k++) end = text.indexOf('\n', end) + 1 || text.length + 1;
    // The line end after the part stays out of the field, in front of `after`.
    this.before = text.slice(0, start);
    this.shown = text.slice(start, end - 1);
    this.after = text.slice(end - 1);
  }

  /** The whole text, with the changes made to the part shown. */
  text() {
    return this.before + this.shown + this.after;
  }

  /** Whether not all of the text is shown. */
  partial() {
    return this.before !== '' || this.after !== '';
  }

  /** Shows a part again after a lot was put into the field; true if less is shown now. */
  shorten() {
    if (this.to - this.from <= this.whole) return false;
    this.cut(this.text(), this.lines, this.from);
    return true;
  }

  /** The part shown was changed to `value`. */
  edit(value) {
    this.lines += lineCount(value) - lineCount(this.shown);
    this.to = this.from + lineCount(value);
    this.shown = value;
  }

  /** Makes sure line `line` (from 0) is shown; true if another part is shown now. */
  reveal(line) {
    if (!this.partial() || line < 0 || line >= this.lines || (line >= this.from && line < this.to)) return false;
    // Some lines before it, most after it: programs are read downwards.
    this.cut(this.text(), this.lines, line - Math.floor(this.part / 10));
    return true;
  }

  /** Shows the part before (-1) or after (1) the one shown. */
  move(way) {
    const from = way < 0 ? this.from - this.part : this.to;
    if (from >= this.lines || (way < 0 && this.from === 0)) return false;
    this.cut(this.text(), this.lines, from);
    return true;
  }
}
