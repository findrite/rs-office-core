// Unit tests for the pure helpers of the extraction and picture tabs.
//   node --test js-tests/helpers.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { prettyXml, hexDump, partKind, groupParts, relKind, decodeXml, conversionRows, standaloneHtml, browserShows } from '../static/extract.js';
import { toLayout, coverage, nodesIn, ocrText, labelColor } from '../static/vision.js';

test('XML is re-indented one element per line, with text kept on its element', () => {
  assert.equal(prettyXml('<a><b>text</b><c/><d><e>x</e></d></a>'), '<a>\n  <b>text</b>\n  <c/>\n  <d>\n    <e>x</e>\n  </d>\n</a>');
  assert.equal(prettyXml('<?xml version="1.0"?><r> <t xml:space="preserve"> kept </t> </r>'), '<?xml version="1.0"?>\n<r>\n  <t xml:space="preserve"> kept </t>\n</r>');
  // Mixed content keeps every piece and its order.
  assert.equal(prettyXml('<p>one<b/>two</p>').replace(/\s+/g, ''), '<p>one<b/>two</p>');
  assert.equal(prettyXml(''), '');
});

test('a part is XML, a picture or binary by its content type, then its name', () => {
  assert.equal(partKind({ name: 'word/document.xml', contentType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml' }), 'xml');
  assert.equal(partKind({ name: '_rels/.rels' }), 'xml');
  assert.equal(partKind({ name: 'word/media/image1.emf' }), 'image');
  assert.equal(partKind({ name: 'word/embeddings/blob.bin' }), 'binary');
  assert.equal(browserShows({ name: 'a.png' }), true);
  assert.equal(browserShows({ name: 'a.emf' }), false);
  assert.equal(relKind('http://schemas.openxmlformats.org/officeDocument/2006/relationships/image'), 'image');
});

test('parts are grouped by folder in package order', () => {
  const groups = groupParts([{ name: '[Content_Types].xml' }, { name: 'word/document.xml' }, { name: 'word/styles.xml' }, { name: 'word/media/a.png' }]);
  assert.deepEqual([...groups.keys()], ['', 'word', 'word/media']);
  assert.equal(groups.get('word').length, 2);
});

test('a hex dump shows offsets, bytes and printable characters', () => {
  const dump = hexDump(new Uint8Array([0x50, 0x4b, 0x03, 0x04, 0x00, 0xff]));
  assert.match(dump, /^000000 {2}50 4b 03 04 00 ff/);
  assert.match(dump, /PK\.\.\.\.$/);
  assert.equal(hexDump(new Uint8Array(40), 16).split('\n').length, 1);
});

test('XML bytes are decoded as UTF-8 unless a byte order mark says UTF-16', () => {
  assert.equal(decodeXml(new TextEncoder().encode('<a>é</a>')), '<a>é</a>');
  assert.equal(decodeXml(new Uint8Array([0xff, 0xfe, 0x3c, 0x00, 0x61, 0x00, 0x2f, 0x00, 0x3e, 0x00])), '<a/>');
});

test('a conversion report sets every count of the source beside the result', () => {
  const rows = conversionRows({ before: { sections: 2, characters: 78, words: 12, types: { paragraph: 4, heading: 1 } }, after: { sections: 2, characters: 78, words: 12, types: { paragraph: 5 } } });
  assert.deepEqual(rows.find((r) => r[0] === 'Sections'), ['Sections', 2, 2, true]);
  assert.deepEqual(rows.find((r) => r[0] === 'heading'), ['heading', 1, 0, false]);
  assert.deepEqual(rows.find((r) => r[0] === 'paragraph'), ['paragraph', 4, 5, false]);
});

test('standalone HTML carries a language and a title and escapes both', () => {
  const html = standaloneHtml('<p>Hi</p>', { title: 'A <b> & C', language: 'en-GB' }, 'file.docx');
  assert.match(html, /<html lang="en-GB">/);
  assert.match(html, /<title>A &lt;b&gt; &amp; C<\/title>/);
  assert.match(html, /<main>\n<p>Hi<\/p>\n<\/main>/);
  // No title: the file name without its extension. A language that is not a tag: English.
  const plain = standaloneHtml('', { language: '"><script>' }, 'report.final.docx');
  assert.match(plain, /<title>report\.final<\/title>/);
  assert.match(plain, /<html lang="en">/);
});

test('a box in picture pixels becomes layout units', () => {
  assert.deepEqual(toLayout({ left: 200, top: 100, width: 400, height: 50 }, 2), [100, 50, 200, 25]);
});

test('a region takes the nodes at least half inside it, each once, in layout order', () => {
  assert.equal(coverage([0, 0, 10, 10], [5, 0, 10, 10]), 0.5);
  assert.equal(coverage([0, 0, 10, 10], [20, 20, 5, 5]), 0);
  const fragments = [
    { box: [10, 10, 100, 20], nodeId: 'a' },
    { box: [10, 35, 100, 20], nodeId: 'b' },
    { box: [10, 60, 100, 20], nodeId: 'b' },
    { box: [0, 0, 1000, 1000], nodeId: 'page' },
    { box: [10, 200, 100, 20], nodeId: 'c' },
    { box: null, nodeId: 'd' },
    { box: [10, 10, 100, 20], nodeId: null },
  ];
  assert.deepEqual(nodesIn([0, 0, 200, 90], fragments), ['a', 'b']);
  assert.deepEqual(nodesIn([0, 500, 10, 10], fragments), []);
});

test('recognised text is given in reading order without blank lines', () => {
  assert.deepEqual(ocrText({ boxes: [{ reading_order: 2, ocr_text: 'second' }, { reading_order: 1, ocr_text: ' first ' }, { reading_order: 3, ocr_text: '' }] }), ['first', 'second']);
  assert.deepEqual(ocrText(null), []);
});

test('a label always gets the same colour', () => {
  assert.equal(labelColor('List-item'), labelColor('list_item'));
  assert.equal(labelColor('Unknown thing'), labelColor('Unknown thing'));
  assert.notEqual(labelColor('Title'), labelColor('Table'));
});
