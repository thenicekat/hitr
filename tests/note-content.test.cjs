const { test, after } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { JSDOM } = require('jsdom');

const dom = new JSDOM('', { runScripts: 'outside-only' });
const source = readFileSync(join(__dirname, '../assets/notes/note-content.js'), 'utf8');
const content = dom.window.eval(`${source}\nnoteContent;`);
after(() => dom.window.close());

test('web links survive saving without importing active attributes', () => {
  const html = '<p><a href="https://example.com/docs?q=a&amp;x=b#notes" onclick="alert(1)" target="_self" style="color:red"><b>Docs</b></a></p>';
  const expected = '<p><a href="https://example.com/docs?q=a&amp;x=b#notes"><b>Docs</b></a></p>';
  assert.equal(content.clean(html), expected);
  assert.equal(content.clean(content.clean(html)), expected);
  assert.equal(content.plain(html), 'Docs');
});

test('links preserve task identities, reminders, and readable outlines', () => {
  const html = '<div data-task-id="task-1" data-remind-at="2000000000000">Read <a href="https://example.com">the docs</a><button data-editor-ui>Remind</button></div>';
  assert.deepEqual(JSON.parse(JSON.stringify(content.outline(html))), [
    { id: 'task-1', text: 'Read the docs', done: false, remind_at: 2000000000000 },
  ]);
  assert.equal(content.clean(html), '<div data-task-id="task-1" data-remind-at="2000000000000">Read <a href="https://example.com/">the docs</a></div>');
});

test('unsafe or incomplete destinations retain their text without a link', () => {
  for (const href of ['javascript:alert(1)', 'data:text/html,hello', 'file:///tmp/note', 'mailto:me@example.com', '//example.com', '/docs', 'https:/example.com', 'https://', 'https://exa\nmple.com', 'https://example.com/hello world']) {
    assert.equal(content.webLink(href), null, href);
    assert.equal(content.clean(`<p><a href="${href}"><em>Keep text</em></a></p>`), '<p><em>Keep text</em></p>', href);
  }
  assert.equal(content.clean('<a href="jav&#x61;script:alert(1)">Keep</a>'), 'Keep');
  assert.equal(content.clean('<a href="https://example.com" onmouseover="alert(1)">Safe<img src=x onerror=alert(1)></a><script>alert(1)</script>'), '<a href="https://example.com/">Safe</a>');
});

test('existing notes keep their formatting and line breaks', () => {
  const html = '<p><strong>Existing</strong> notes<br>remain</p>';
  assert.equal(content.clean(html), html);
  assert.equal(content.plain(html), 'Existing notes\nremain');
});

test('editor keeps ordinary clicks editable and routes modifier-clicks to the desktop', async () => {
  const editorDom = new JSDOM('<div id="note-format-toolbar"><button data-action="link">Link</button></div><div id="note-editor" contenteditable="true" tabindex="0"></div><div id="note-reminder-popup"></div>', { runScripts: 'outside-only' });
  const { window } = editorDom;
  const messages = [], commands = [];
  window.dioxus = {
    recv: async () => '<p><a href="https://example.com/">Docs</a></p>',
    send: value => messages.push(value),
  };
  window.document.execCommand = (command, ui, value) => {
    commands.push({ command, value, selection: window.getSelection().toString() });
    return true;
  };
  const editorSource = readFileSync(join(__dirname, '../assets/notes/note-editor.js'), 'utf8');
  const running = window.eval(`(async () => {${source}\n${editorSource}\n})()`);
  await new Promise(resolve => setImmediate(resolve));
  const root = window.document.getElementById('note-editor');
  try {
    const link = root.querySelector('a');
    const ordinary = new window.MouseEvent('click', { bubbles: true, cancelable: true });
    link.dispatchEvent(ordinary);
    assert.equal(ordinary.defaultPrevented, true);
    assert.equal(messages.filter(message => message.open_link).length, 0);
    link.dispatchEvent(new window.MouseEvent('click', { bubbles: true, cancelable: true, metaKey: true }));
    assert.equal(messages.at(-1).open_link, 'https://example.com/');

    const range = window.document.createRange();
    range.selectNodeContents(link);
    window.getSelection().removeAllRanges();
    window.getSelection().addRange(range);
    root.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'k', metaKey: true, bubbles: true, cancelable: true }));
    const form = window.document.querySelector('.link-popover');
    assert.equal(form.getAttribute('aria-label'), 'Edit link');
    const input = form.querySelector('input');
    const save = form.querySelector('[type="submit"]');
    input.value = 'javascript:alert(1)';
    input.dispatchEvent(new window.Event('input'));
    assert.equal(save.disabled, true);
    input.value = 'https://example.com/new';
    input.dispatchEvent(new window.Event('input'));
    assert.equal(save.disabled, false);
    form.dispatchEvent(new window.Event('submit', { cancelable: true }));
    assert.equal(commands.at(-1).command, 'createLink');
    assert.equal(commands.at(-1).value, 'https://example.com/new');
    assert.equal(commands.at(-1).selection, 'Docs');
    assert.equal(window.document.querySelector('.link-popover'), null);

    range.selectNodeContents(root); range.collapse(false);
    window.getSelection().removeAllRanges(); window.getSelection().addRange(range);
    const paste = new window.Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(paste, 'clipboardData', { value: { getData: () => 'https://example.com/?q=<tag>' } });
    root.dispatchEvent(paste);
    assert.equal(commands.at(-1).command, 'insertHTML');
    assert.match(commands.at(-1).value, /<a href="https:\/\/example.com\/\?q=%3Ctag%3E">/);
    assert.match(commands.at(-1).value, /&lt;tag&gt;/);
  } finally {
    root.remove();
    await running;
    editorDom.window.close();
  }
});

test('search and word count see formatted text without transient task controls', () => {
  const html = '<blockquote>Ship <strike>today</strike></blockquote><pre>GET /events</pre><div data-task-id="t">Review<button data-editor-ui>Remind</button></div>';
  const note = content.inspect(html, true);
  assert.equal(note.plain, 'Ship today\nGET /events\nReview');
  assert.equal(note.lines[0].text, 'Review');
  assert.equal(note.html, '<blockquote>Ship <strike>today</strike></blockquote><pre>GET /events</pre><div data-task-id="t">Review</div>');
});
