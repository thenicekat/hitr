const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { JSDOM } = require('jsdom');

test('request tabs wrap, activate on focus movement and preserve editor shortcuts', t => {
  const dom = new JSDOM('<div class="req-tabs"></div><textarea></textarea>', {
    runScripts: 'outside-only',
  });
  const { window } = dom;
  t.after(() => window.close());
  const { document } = window;
  window.eval(readFileSync(join(__dirname, '../assets/workspace/workspace.js'), 'utf8'));

  // Dioxus mounts the editor after the workspace script is loaded.
  const activations = [];
  const tabs = Array.from({ length: 4 }, (_, index) => {
    const tab = document.createElement('button');
    tab.setAttribute('role', 'tab');
    tab.addEventListener('click', () => activations.push(index));
    document.querySelector('.req-tabs').append(tab);
    return tab;
  });
  const press = (key, modifiers = {}) => document.activeElement.dispatchEvent(
    new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...modifiers })
  );

  tabs[0].focus();
  for (const [key, index] of [['ArrowLeft', 3], ['ArrowRight', 0], ['End', 3], ['Home', 0]]) {
    assert.equal(press(key), false);
    assert.equal(document.activeElement, tabs[index]);
  }
  assert.equal(press('ArrowRight', { metaKey: true }), true);
  assert.equal(press('Tab'), true);
  document.querySelector('textarea').focus();
  assert.equal(press('Home'), true);
  assert.deepEqual(activations, [3, 0, 3, 0]);
});
