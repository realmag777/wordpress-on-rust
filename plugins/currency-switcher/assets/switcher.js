// Currency switcher: keeps the choice in the core cookie bs_currency, cleans ?currency= from the
// address, closes the dropdown on the outside click, and (when enabled) picks the currency from the
// browser language/region on the first visit.
(function () {
  var COOKIE = 'bs_currency';
  function getCookie() {
    var m = document.cookie.match(/(?:^|;\s*)bs_currency=([A-Z]{3})/);
    return m ? m[1] : '';
  }
  function setCookie(code) {
    document.cookie = COOKIE + '=' + code + '; path=/; max-age=31536000; SameSite=Lax' + (location.protocol === 'https:' ? '; Secure' : '');
  }
  function offered(root) {
    return Array.prototype.map.call(root.querySelectorAll('a[href*="currency="]'), function (a) {
      return (a.getAttribute('href').match(/currency=([A-Z]{3})/) || [])[1];
    }).filter(Boolean);
  }
  // Clicks: set the cookie and reload the same page without the parameter.
  document.addEventListener('click', function (e) {
    var a = e.target.closest && e.target.closest('.currency-switcher a[href*="currency="]');
    if (!a) return;
    var code = (a.getAttribute('href').match(/currency=([A-Z]{3})/) || [])[1];
    if (!code) return;
    e.preventDefault();
    setCookie(code);
    var url = new URL(window.location.href);
    url.searchParams.delete('currency');
    window.location.href = url.toString();
  });
  document.addEventListener('click', function (e) {
    document.querySelectorAll('details.currency-switcher[open]').forEach(function (d) {
      if (!d.contains(e.target)) d.removeAttribute('open');
    });
  });
  // The server already set the cookie for ?currency=: drop the parameter from the address bar.
  if (/[?&]currency=[A-Z]{3}/.test(location.search) && window.history && history.replaceState) {
    var u = new URL(window.location.href);
    u.searchParams.delete('currency');
    history.replaceState(null, '', u.toString());
  }
  // First visit: browser language/region -> currency (only once, never for an explicit choice).
  var root = document.querySelector('.currency-switcher.cs-detect-browser');
  if (root && !getCookie() && !/bot|crawl|spider|slurp/i.test(navigator.userAgent)) {
    try {
      if (sessionStorage.getItem('bs_currency_detected')) return;
      sessionStorage.setItem('bs_currency_detected', '1');
    } catch (err) { return; }
    var codes = offered(root);
    var euro = ['AT', 'BE', 'HR', 'CY', 'EE', 'FI', 'FR', 'DE', 'GR', 'IE', 'IT', 'LV', 'LT', 'LU', 'MT', 'NL', 'PT', 'SK', 'SI', 'ES'];
    var langRegion = { uk: 'UA', pl: 'PL', cs: 'CZ', en: '', de: 'DE', fr: 'FR', it: 'IT', es: 'ES' };
    var pick = '';
    (navigator.languages || [navigator.language || '']).some(function (tag) {
      var parts = String(tag).split('-');
      var region = (parts[1] || langRegion[parts[0]] || '').toUpperCase();
      if (!region) return false;
      var code = euro.indexOf(region) >= 0 ? 'EUR' : codes.filter(function (c) { return c.slice(0, 2) === region; })[0];
      if (code && codes.indexOf(code) >= 0) { pick = code; return true; }
      return false;
    });
    var shown = root.querySelector('.cs-current a');
    var now = shown ? (shown.getAttribute('href').match(/currency=([A-Z]{3})/) || [])[1] : '';
    if (pick) {
      setCookie(pick);
      if (pick !== now) window.location.reload();
    }
  }
})();
