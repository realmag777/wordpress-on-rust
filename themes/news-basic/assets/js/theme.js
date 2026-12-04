// News Basic: mobile menu toggle and today's date in the top bar.
(function () {
  var nav = document.querySelector('.primary-nav');
  var toggle = document.querySelector('.menu-toggle');
  if (nav && toggle) {
    toggle.addEventListener('click', function () {
      var open = nav.classList.toggle('is-open');
      toggle.setAttribute('aria-expanded', open ? 'true' : 'false');
    });
  }
  var today = document.querySelector('[data-today]');
  if (today) {
    today.textContent = new Date().toLocaleDateString(document.documentElement.lang || undefined, {
      weekday: 'long', year: 'numeric', month: 'long', day: 'numeric'
    });
  }
  // Comment author fields saved with the cookies opt-in are filled here, not on the server: pages may be cached.
  var consent = document.getElementById('wp-comment-cookies-consent');
  if (consent) {
    var saved = {};
    document.cookie.split('; ').forEach(function (kv) {
      var i = kv.indexOf('=');
      if (kv.slice(0, i).indexOf('bs_comment_author') === 0) {
        try { saved[kv.slice(0, i)] = decodeURIComponent(kv.slice(i + 1).replace(/\+/g, ' ')); } catch (err) { /* ignore a broken cookie */ }
      }
    });
    [['author', 'bs_comment_author'], ['email', 'bs_comment_author_email'], ['url', 'bs_comment_author_url']].forEach(function (p) {
      var el = document.getElementById(p[0]);
      if (el && saved[p[1]]) el.value = saved[p[1]];
    });
    if (saved.bs_comment_author) consent.checked = true;
  }
  // Reply links move the comment form under the comment (like comment-reply.js).
  var respond = document.getElementById('respond');
  var parent = document.getElementById('comment_parent');
  var cancel = document.getElementById('cancel-comment-reply-link');
  if (respond && parent && cancel) {
    var home = document.createElement('div');
    respond.parentNode.insertBefore(home, respond);
    document.addEventListener('click', function (e) {
      var link = e.target.closest && e.target.closest('.comment-reply-link');
      if (!link) return;
      e.preventDefault();
      var below = document.getElementById(link.getAttribute('data-belowelement'));
      if (!below) return;
      below.parentNode.insertBefore(respond, below.nextSibling);
      parent.value = link.getAttribute('data-commentid');
      cancel.hidden = false;
      var field = document.getElementById('comment');
      if (field) field.focus();
    });
    cancel.addEventListener('click', function (e) {
      e.preventDefault();
      parent.value = '0';
      cancel.hidden = true;
      home.parentNode.insertBefore(respond, home);
    });
  }
})();
