// The note HTML is the source of truth. Transient editor controls are never saved.
const noteContent = (() => {
  const allowed = new Set(['A', 'B', 'STRONG', 'I', 'EM', 'U', 'S', 'STRIKE', 'H2', 'H3', 'P', 'DIV', 'UL', 'OL', 'LI', 'BR', 'BLOCKQUOTE', 'CODE', 'PRE']);
  const blocks = new Set(['DIV', 'P', 'H2', 'H3', 'LI', 'BLOCKQUOTE', 'PRE']);
  const validId = id => /^[a-zA-Z0-9_-]{1,80}$/.test(id || '');
  const validTime = value => /^\d{1,16}$/.test(value || '') && Number(value) > 0 && Number(value) <= 8640000000000000;

  function webLink(value) {
    const text = (value || '').trim();
    if (!/^https?:\/\//i.test(text) || /[\s\u0000-\u001f\u007f]/.test(text)) return null;
    try {
      const url = new URL(text);
      return url.hostname ? url.href : null;
    } catch { return null; }
  }

  function sanitized(html) {
    const parsed = new DOMParser().parseFromString(html, 'text/html');
    const output = document.createElement('div');
    function copy(source, destination) {
      for (const child of source.childNodes) {
        if (child.nodeType === Node.TEXT_NODE) destination.append(document.createTextNode(child.textContent));
        else if (child.nodeType === Node.ELEMENT_NODE) {
          if (child.hasAttribute('data-editor-ui') || ['SCRIPT', 'STYLE', 'IFRAME', 'OBJECT'].includes(child.tagName)) continue;
          if (allowed.has(child.tagName)) {
            const href = child.tagName === 'A' ? webLink(child.getAttribute('href')) : null;
            if (child.tagName === 'A' && !href) { copy(child, destination); continue; }
            const element = document.createElement(child.tagName.toLowerCase());
            if (href) element.setAttribute('href', href);
            if (blocks.has(child.tagName) && validId(child.dataset.taskId)) {
              element.dataset.taskId = child.dataset.taskId;
              if (validId(child.dataset.stackId)) element.dataset.stackId = child.dataset.stackId;
              if (child.dataset.done === 'true') element.dataset.done = 'true';
              if (validTime(child.dataset.remindAt) && child.dataset.done !== 'true') element.dataset.remindAt = child.dataset.remindAt;
            }
            copy(child, element);
            destination.append(element);
          } else copy(child, destination);
        }
      }
    }
    copy(parsed.body, output);
    return output;
  }

  function text(node) {
    if (node.nodeType === Node.TEXT_NODE) return node.textContent;
    if (node.nodeName === 'BR') return '\n';
    let output = '';
    for (const child of node.childNodes) {
      const block = blocks.has(child.nodeName) || ['UL', 'OL'].includes(child.nodeName);
      if (block && output && !output.endsWith('\n')) output += '\n';
      output += text(child);
      if (block && !output.endsWith('\n')) output += '\n';
    }
    return output;
  }

  function tasks(root) {
    return [...root.querySelectorAll('[data-task-id]')].map(line => ({
      id: line.dataset.taskId,
      text: text(line).split('\n').find(text => text.trim())?.trim() || 'Untitled task',
      done: line.dataset.done === 'true',
      remind_at: line.dataset.remindAt ? Number(line.dataset.remindAt) : null,
    }));
  }

  function inspect(html, includeHtml = false) {
    const root = sanitized(html);
    const note = { plain: text(root).trimEnd(), lines: tasks(root) };
    if (includeHtml) note.html = root.innerHTML;
    return note;
  }

  return {
    clean: html => sanitized(html).innerHTML,
    plain: html => text(sanitized(html)).trimEnd(),
    outline: html => tasks(sanitized(html)),
    inspect, validId, webLink,
  };
})();
