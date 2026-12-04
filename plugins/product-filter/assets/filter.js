// Product filter: builds a normalized URL from the form (one parameter per key, values joined with
// commas and sorted), applies it on change (autosubmit) and, with no-reload on, swaps the results and
// the forms from the fetched page (history keeps every state). Without JavaScript the form is a GET form.
// Widgets: double sliders (numbers and ordered terms), chained drop-downs, collapsible sections and
// subcategory lists.
(function () {
  function formUrl(form) {
    var data = {};
    Array.prototype.forEach.call(form.elements, function (el) {
      if (!el.name || el.disabled || el.type === 'submit') return;
      if ((el.type === 'checkbox' || el.type === 'radio') && !el.checked) return;
      var v = (el.value || '').trim();
      if (!v) return;
      (data[el.name] = data[el.name] || []).push(v);
    });
    var url = new URL(form.getAttribute('action') || window.location.pathname, window.location.origin);
    Object.keys(data).sort().forEach(function (k) {
      var vals = data[k].filter(function (v, i, a) { return a.indexOf(v) === i; }).sort();
      url.searchParams.set(k, vals.join(','));
    });
    return url;
  }
  function selectors(form) {
    var conf = form.querySelector('.pf-config');
    return ((conf && conf.getAttribute('title')) || '#content, #primary, main').split(',').map(function (s) { return s.trim(); }).filter(Boolean);
  }
  var busy = null;
  function load(url, push, form) {
    if (!form.classList.contains('pf-noreload') || !window.fetch || !window.DOMParser) {
      window.location.assign(url.toString());
      return;
    }
    if (busy) busy.abort();
    busy = new AbortController();
    document.documentElement.classList.add('pf-loading');
    fetch(url.toString(), { credentials: 'same-origin', signal: busy.signal, headers: { 'x-requested-with': 'product-filter' } })
      .then(function (r) { return r.text(); })
      .then(function (html) {
        var doc = new DOMParser().parseFromString(html, 'text/html');
        var sel = selectors(form).find(function (s) { return document.querySelector(s) && doc.querySelector(s); });
        if (!sel) { window.location.assign(url.toString()); return; }
        document.querySelector(sel).replaceWith(doc.querySelector(sel));
        // Forms outside the results (sidebar) get their new counts too.
        var fresh = doc.querySelectorAll('form.pf-form');
        document.querySelectorAll('form.pf-form').forEach(function (f, i) { if (fresh[i] && document.contains(f)) f.replaceWith(fresh[i]); });
        if (doc.title) document.title = doc.title;
        if (push) history.pushState({ pf: true }, '', url.toString());
        var focus = document.querySelector(sel);
        if (focus && focus.getBoundingClientRect().top < 0) focus.scrollIntoView({ block: 'start' });
        init(document);
      })
      .catch(function (e) { if (e.name !== 'AbortError') window.location.assign(url.toString()); })
      .then(function () { document.documentElement.classList.remove('pf-loading'); });
  }

  // ---- double sliders: the two range inputs write the hidden / number inputs that carry the values;
  // the full range sends nothing (no filter).
  function num(v) { var n = parseFloat(v); return isNaN(n) ? null : n; }
  function fmt(n) { return Math.round(n * 100) / 100; }
  function sliderSync(box, changed) {
    var lo = box.querySelector('input.pf-lo'), hi = box.querySelector('input.pf-hi');
    if (!lo || !hi) return;
    var a = num(lo.value), b = num(hi.value);
    if (a > b) { if (changed === lo) { lo.value = b; a = b; } else { hi.value = a; b = a; } }
    var min = num(box.getAttribute('data-min')), max = num(box.getAttribute('data-max'));
    var pre = box.getAttribute('data-prefix') || '', post = box.getAttribute('data-postfix') || '';
    var outLo = box.querySelector('.pf-out-lo'), outHi = box.querySelector('.pf-out-hi');
    var span = max - min || 1;
    box.style.setProperty('--pf-a', ((a - min) / span * 100) + '%');
    box.style.setProperty('--pf-b', ((b - min) / span * 100) + '%');
    if (box.classList.contains('pf-terms-slider')) {
      var slugs = (box.getAttribute('data-values') || '').split(','), names = (box.getAttribute('data-labels') || '').split('|');
      if (outLo) outLo.textContent = names[a] || '';
      if (outHi) outHi.textContent = names[b] || '';
      var hidden = box.querySelector('.pf-terms-value');
      if (hidden && changed) hidden.value = (a === min && b === max) ? '' : slugs.slice(a, b + 1).join(',');
      return;
    }
    if (outLo) outLo.textContent = pre + fmt(a) + post;
    if (outHi) outHi.textContent = pre + fmt(b) + post;
    if (changed) {
      var nlo = box.querySelector('.pf-num-lo'), nhi = box.querySelector('.pf-num-hi');
      if (nlo) nlo.value = a === min ? '' : fmt(a);
      if (nhi) nhi.value = b === max ? '' : fmt(b);
    }
  }
  function initSlider(box) {
    if (box.getAttribute('data-pf-ready')) return;
    box.setAttribute('data-pf-ready', '1');
    var lo = box.querySelector('input.pf-lo'), hi = box.querySelector('input.pf-hi');
    [lo, hi].forEach(function (r) {
      if (!r) return;
      r.addEventListener('input', function () { sliderSync(box, r); });
      // Apply when the thumb is released.
      r.addEventListener('change', function (e) {
        e.stopPropagation();
        sliderSync(box, r);
        var form = box.closest('form.pf-form');
        if (form && form.classList.contains('pf-autosubmit')) load(formUrl(form), true, form);
      });
    });
    // Number fields move the thumbs.
    Array.prototype.forEach.call(box.querySelectorAll('input[type=number]'), function (n) {
      n.addEventListener('input', function () {
        var v = num(n.value);
        var r = n.classList.contains('pf-num-lo') ? lo : hi;
        if (r) r.value = v === null ? (r === lo ? r.min : r.max) : v;
        sliderSync(box, null);
      });
    });
    sliderSync(box, null);
  }

  function init(root) {
    Array.prototype.forEach.call(root.querySelectorAll('form.pf-form .pf-slider'), initSlider);
    root.querySelectorAll('form.pf-form.pf-autosubmit').forEach(function (f) { f.classList.add('pf-js'); });
  }

  document.addEventListener('change', function (e) {
    var form = e.target.closest && e.target.closest('form.pf-form');
    if (!form) return;
    // Chained drop-downs: a new choice clears the levels below it.
    if (e.target.classList.contains('pf-level')) {
      var level = +e.target.getAttribute('data-level');
      Array.prototype.forEach.call(e.target.parentNode.querySelectorAll('select.pf-level'), function (s) {
        if (+s.getAttribute('data-level') > level) { s.value = ''; }
      });
    }
    if (!form.classList.contains('pf-autosubmit')) return;
    if (e.target.type === 'number' || e.target.type === 'search' || e.target.type === 'range') return; // applied on Enter / the button / release
    load(formUrl(form), true, form);
  });
  document.addEventListener('submit', function (e) {
    var form = e.target.closest && e.target.closest('form.pf-form');
    if (!form) return;
    e.preventDefault();
    load(formUrl(form), true, form);
  });
  document.addEventListener('click', function (e) {
    var t = e.target.closest && e.target.closest('form.pf-form .pf-collapse, form.pf-form .pf-open-children');
    if (t) {
      e.preventDefault();
      var open = t.getAttribute('aria-expanded') !== 'true';
      t.setAttribute('aria-expanded', open ? 'true' : 'false');
      var body = t.classList.contains('pf-collapse') ? document.getElementById(t.getAttribute('aria-controls')) : t.parentNode.querySelector(':scope > .pf-children');
      if (body) body.classList.toggle('pf-hide', !open);
      var item = t.closest('.pf-item');
      if (item && t.classList.contains('pf-collapse')) item.classList.toggle('pf-closed', !open);
      return;
    }
    var a = e.target.closest && e.target.closest('form.pf-form a.pf-chip, form.pf-form a.pf-reset, form.pf-form a.pf-reset-link');
    if (!a) return;
    e.preventDefault();
    load(new URL(a.href, window.location.origin), true, a.closest('form.pf-form'));
  });
  window.addEventListener('popstate', function () {
    var form = document.querySelector('form.pf-form.pf-noreload');
    if (form) load(new URL(window.location.href), false, form);
  });
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', function () { init(document); }); else init(document);
})();
