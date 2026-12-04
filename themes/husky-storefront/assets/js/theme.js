// HUSKY Storefront: the storefront-child menus (Compatible drop-down, mobile menu, sticky bar),
// WooCommerce product tabs and gallery thumbnails, wishlist/compare toggles kept in this browser.
(function () {
  'use strict';

  function on(id, fn) {
    var el = document.getElementById(id) || document.querySelector(id);
    if (!el) return;
    el.addEventListener('click', fn);
    el.addEventListener('keydown', function (e) { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); fn(e); } });
  }

  function start() {
    on('.catemenu-toggler', function () { document.getElementById('catemenu').classList.toggle('catmenu-hidden'); });
    on('mobile-menu-trigger', function () { document.getElementById('mobile-menu').classList.toggle('mobmenuvisible'); });
    on('mobimenuclosebutton', function () { document.getElementById('mobile-menu').classList.remove('mobmenuvisible'); });

    var bar = document.getElementById('head-menubar-line');
    if (bar) {
      var sticky = function () { bar.classList.toggle('sticky-menu-active', window.scrollY > 200); };
      window.addEventListener('scroll', sticky, { passive: true });
      sticky();
    }

    // Product tabs (woocommerce single-product.js).
    Array.prototype.forEach.call(document.querySelectorAll('.wc-tabs-wrapper'), function (wrap) {
      var tabs = wrap.querySelectorAll('.wc-tabs li');
      var panels = wrap.querySelectorAll('.wc-tab');
      function show(hash) {
        Array.prototype.forEach.call(tabs, function (li) {
          var a = li.querySelector('a');
          var act = a && a.getAttribute('href') === hash;
          li.classList.toggle('active', act);
          if (a) a.setAttribute('aria-selected', act ? 'true' : 'false');
        });
        Array.prototype.forEach.call(panels, function (p) { p.hidden = '#' + p.id !== hash; });
      }
      Array.prototype.forEach.call(tabs, function (li) {
        var a = li.querySelector('a');
        if (a) a.addEventListener('click', function (e) { e.preventDefault(); show(a.getAttribute('href')); });
      });
      if (location.hash === '#reviews' || /^#comment-/.test(location.hash)) show('#tab-reviews');
      Array.prototype.forEach.call(document.querySelectorAll('a.woocommerce-review-link'), function (a) {
        a.addEventListener('click', function () { show('#tab-reviews'); });
      });
    });

    // Gallery thumbnails swap the main image.
    Array.prototype.forEach.call(document.querySelectorAll('.woocommerce-product-gallery'), function (g) {
      var main = g.querySelector('.woocommerce-product-gallery__image img');
      var link = g.querySelector('.woocommerce-product-gallery__image a');
      Array.prototype.forEach.call(g.querySelectorAll('a.husky-gallery-thumb'), function (a) {
        a.addEventListener('click', function (e) {
          if (!main) return;
          e.preventDefault();
          main.removeAttribute('srcset');
          main.src = a.href;
          if (link) link.href = a.href;
          Array.prototype.forEach.call(g.querySelectorAll('.flex-control-thumbs img'), function (i) { i.classList.remove('flex-active'); });
          var img = a.querySelector('img');
          if (img) img.classList.add('flex-active');
        });
      });
    });

    // Wishlist / compare: the demo buttons, remembered per browser.
    ['wishlist', 'compare'].forEach(function (kind) {
      var key = 'husky_' + kind;
      var list = [];
      try { list = JSON.parse(localStorage.getItem(key) || '[]'); } catch (e) { list = []; }
      Array.prototype.forEach.call(document.querySelectorAll('.add-to-' + kind), function (b) {
        var id = b.getAttribute('data-product');
        var set = function () {
          var act = list.indexOf(id) >= 0;
          b.classList.toggle('active', act);
          b.setAttribute('aria-pressed', act ? 'true' : 'false');
        };
        set();
        b.addEventListener('click', function () {
          var i = list.indexOf(id);
          if (i >= 0) list.splice(i, 1); else list.push(id);
          try { localStorage.setItem(key, JSON.stringify(list)); } catch (e) { /* private mode */ }
          set();
        });
      });
    });
  }

  // Comments (the same code as news-basic).
  function comments() {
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
  }

  function boot() { start(); comments(); }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot); else boot();
})();
