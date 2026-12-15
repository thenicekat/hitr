// One focus stack per web view. The vault can open over imports or activity.
(() => {
  const selector = '.modal-bg .modal, .mcp-help, .preferences';
  const stack = [];
  const controls = dialog => [...dialog.querySelectorAll('button, input, select, textarea, summary, [tabindex]')]
    .filter(el => el.tabIndex >= 0 && !el.matches(':disabled') && el.getClientRects().length);
  let pointerTarget;
  document.addEventListener('pointerdown', event => {
    // WebKit on macOS doesn't normally focus buttons when clicked.
    pointerTarget = event.target.closest('button, summary');
  }, true);
  document.addEventListener('keydown', event => {
    pointerTarget = null;
    const dialog = stack.at(-1)?.dialog;
    if (!dialog) return;
    if (event.key === 'Escape') {
      // Commands handles Escape one level at a time, including its Actions panel.
      if (dialog.matches('.commands')) return;
      const close = dialog.querySelector('.mcp-close') ||
        (dialog.matches('.preferences') && document.querySelector('.settings-button')) ||
        [...dialog.querySelectorAll('button')].find(el => /^(cancel|done)$/i.test(el.textContent.trim()));
      if (close && !close.disabled) {
        event.preventDefault();
        event.stopPropagation();
        close.click();
      }
    } else if (event.key === 'Tab') {
      const items = controls(dialog);
      const first = items[0], last = items.at(-1);
      if (!dialog.contains(document.activeElement) || document.activeElement === (event.shiftKey ? first : last)) {
        event.preventDefault();
        (event.shiftKey ? last : first)?.focus();
      }
    }
  }, true);
  const refresh = () => {
    while (stack.length && !stack.at(-1).dialog.isConnected) {
      const { trigger } = stack.pop();
      if (trigger?.isConnected) trigger.focus({ preventScroll: true });
    }
    for (const dialog of document.querySelectorAll(selector)) {
      if (stack.some(item => item.dialog === dialog)) continue;
      const trigger = pointerTarget?.isConnected ? pointerTarget : document.activeElement;
      pointerTarget = null;
      stack.push({dialog,trigger});
      dialog.setAttribute('role','dialog');
      dialog.setAttribute('aria-modal','true');
      const heading = dialog.querySelector('h3');
      if (heading && !dialog.hasAttribute('aria-label')) dialog.setAttribute('aria-label', heading.textContent);
      dialog.querySelectorAll('label').forEach((label,index) => {
        const field = label.nextElementSibling;
        if (!label.htmlFor && field?.matches('input,select,textarea')) {
          field.id ||= `dialog-${stack.length}-field-${index}`;
          label.htmlFor = field.id;
        }
      });
      queueMicrotask(() => {
        if (stack.at(-1)?.dialog !== dialog) return;
        (dialog.querySelector('[autofocus],.mcp-close') || controls(dialog)[0])?.focus({preventScroll:true});
      });
    }
  };
  new MutationObserver(records => {
    if (stack.length || records.some(r => [...r.addedNodes].some(n =>
      n.nodeType === 1 && (n.matches(selector + ',.modal-bg') || n.querySelector(selector))))) refresh();
  }).observe(document.body,{childList:true,subtree:true});
  refresh();
})();
