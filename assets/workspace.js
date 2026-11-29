// Native-feeling keyboard navigation and consistent dialog behavior.
(() => {
  const seen = new WeakSet();
  let currentDialog = null, previousFocus = null;
  const attach = () => {
    if (currentDialog && !currentDialog.isConnected) { if (previousFocus?.isConnected) previousFocus.focus(); currentDialog=null; }
    document.querySelectorAll('.modal-bg .modal').forEach(dialog => {
      if (seen.has(dialog)) return;
      seen.add(dialog);
      const previous = document.activeElement;
      currentDialog=dialog; previousFocus=previous;
      dialog.setAttribute('role', 'dialog');
      dialog.setAttribute('aria-modal', 'true');
      const heading = dialog.querySelector('h3');
      if (heading && !dialog.hasAttribute('aria-label')) dialog.setAttribute('aria-label', heading.textContent);
      dialog.querySelectorAll('label').forEach((label,index) => {
        const field = label.nextElementSibling;
        if (!label.htmlFor && field?.matches('input,select,textarea')) {
          field.id ||= `dialog-field-${index}`; label.htmlFor = field.id;
        }
      });
      const fields = () => [...dialog.querySelectorAll('button:not(:disabled),input:not(:disabled),select:not(:disabled),textarea:not(:disabled),summary')].filter(element => element.getClientRects().length);
      queueMicrotask(() => (dialog.querySelector('[autofocus]') || fields()[0])?.focus());
      dialog.addEventListener('keydown', event => {
        if (dialog !== [...document.querySelectorAll('.modal-bg .modal')].at(-1)) return;
        if (event.key === 'Escape') {
          const cancel = [...dialog.querySelectorAll('button')].find(button => /^(cancel|done)$/i.test(button.textContent.trim()));
          if (cancel && !cancel.disabled) { event.preventDefault(); event.stopPropagation(); cancel.click(); previous?.focus(); }
        }
        if (event.key === 'Tab') {
          const items = fields(), first=items[0], last=items.at(-1);
          if (event.shiftKey && document.activeElement===first) { event.preventDefault();last?.focus(); }
          else if (!event.shiftKey && document.activeElement===last) { event.preventDefault();first?.focus(); }
        }
      });
    });
    const divider=document.getElementById('response-divider');
    if(divider && !seen.has(divider)) {
      seen.add(divider);
      const panel=divider.closest('main');
      const resize=height=>{const max=panel.clientHeight*.7;panel.style.setProperty('--editor-height',`${Math.max(220,Math.min(max,height))}px`);};
      divider.addEventListener('pointerdown',event=>{event.preventDefault();divider.setPointerCapture(event.pointerId);});
      divider.addEventListener('pointermove',event=>{if(divider.hasPointerCapture(event.pointerId))resize(event.clientY-panel.getBoundingClientRect().top);});
      divider.addEventListener('keydown',event=>{if(['ArrowUp','ArrowDown'].includes(event.key)){event.preventDefault();resize(panel.querySelector('.req-editor').clientHeight+(event.key==='ArrowUp'?-24:24));}});
    }
  };
  new MutationObserver(attach).observe(document.body,{childList:true,subtree:true});attach();
  document.addEventListener('keydown',event=>{
    if(!['ArrowDown','ArrowUp'].includes(event.key)||!event.target.matches('.request-row,.draft-row'))return;
    const rows=[...document.querySelectorAll('.request-row,.draft-row')];
    const next=rows[rows.indexOf(event.target)+(event.key==='ArrowDown'?1:-1)];
    if(next){event.preventDefault();next.focus();next.click();}
  });
})();
