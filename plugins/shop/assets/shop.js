// Shop: the sorting select submits its form on change (like WooCommerce), keeping other parameters.
(function () {
  document.addEventListener('change', function (e) {
    var select = e.target;
    if (!select.matches || !select.matches('.woocommerce-ordering select.orderby')) return;
    var url = new URL(window.location.href);
    url.searchParams.set('orderby', select.value);
    url.searchParams.delete('paged');
    // Sorting starts again from the first page.
    url.pathname = url.pathname.replace(/\/page\/\d+\/?$/, '/');
    window.location.href = url.toString();
  });
})();

// Variable products (WooCommerce add-to-cart-variation.js): the chosen attributes pick a variation;
// its price, stock, SKU and image are shown, options without an available variation are disabled.
(function () {
  function init(form) {
    var variations;
    try { variations = JSON.parse(form.getAttribute('data-product_variations') || '[]'); } catch (err) { variations = []; }
    var selects = Array.prototype.slice.call(form.querySelectorAll('.variations select'));
    var box = form.querySelector('.single_variation');
    var button = form.querySelector('.single_add_to_cart_button');
    var wrap = form.querySelector('.variations_button');
    var idInput = form.querySelector('input.variation_id');
    var reset = form.querySelector('.reset_variations');
    var product = form.closest('.product');
    var sku = product && product.querySelector('.product_meta .sku');
    var skuDefault = sku ? sku.textContent : '';
    var img = product && product.querySelector('.woocommerce-product-gallery__image img');
    var imgDefault = img ? { src: img.getAttribute('src'), srcset: img.getAttribute('srcset'), alt: img.getAttribute('alt') } : null;

    function chosen() {
      var c = {};
      selects.forEach(function (s) { c[s.name.replace(/^attribute_/, '')] = s.value; });
      return c;
    }
    // A variation fits when every attribute it fixes is the chosen one ("" in the variation = any).
    function fits(v, c, skip) {
      return Object.keys(v.attributes || {}).every(function (k) {
        if (k === skip) return true;
        var want = v.attributes[k];
        return !want || !c[k] || c[k] === want;
      });
    }
    function update() {
      var c = chosen();
      var complete = selects.every(function (s) { return s.value !== ''; });
      // Options that no available variation offers with the other choices are disabled.
      selects.forEach(function (s) {
        var key = s.name.replace(/^attribute_/, '');
        Array.prototype.forEach.call(s.options, function (o) {
          if (!o.value) return;
          var probe = Object.assign({}, c);
          probe[key] = o.value;
          o.disabled = !variations.some(function (v) { return v.is_purchasable && fits(v, probe, null) && (!v.attributes[key] || v.attributes[key] === o.value); });
        });
      });
      var match = complete ? variations.filter(function (v) { return fits(v, c, null); })[0] : null;
      if (reset) reset.hidden = !selects.some(function (s) { return s.value !== ''; });
      if (match) {
        var html = '';
        if (match.description) html += '<div class="woocommerce-variation-description">' + match.description.replace(/</g, '&lt;') + '</div>';
        if (match.price_html) html += '<div class="woocommerce-variation-price"><span class="price">' + match.price_html + '</span></div>';
        html += '<div class="woocommerce-variation-availability">' + (match.is_in_stock ? (match.stock_status === 'onbackorder' ? '<p class="stock available-on-backorder">Available on backorder</p>' : '<p class="stock in-stock">In stock</p>') : '<p class="stock out-of-stock">Out of stock</p>') + '</div>';
        box.innerHTML = html;
        box.style.display = '';
        var ok = match.is_purchasable && match.is_in_stock;
        idInput.value = ok ? match.variation_id : '0';
        button.classList.toggle('disabled', !ok);
        button.classList.remove('wc-variation-selection-needed');
        button.classList.toggle('wc-variation-is-unavailable', !ok);
        wrap.classList.toggle('woocommerce-variation-add-to-cart-disabled', !ok);
        wrap.classList.toggle('woocommerce-variation-add-to-cart-enabled', ok);
        if (sku) sku.textContent = match.sku || skuDefault;
        if (img && match.image && match.image.src) { img.setAttribute('src', match.image.src); img.removeAttribute('srcset'); }
        else if (img && imgDefault) { img.setAttribute('src', imgDefault.src); if (imgDefault.srcset) img.setAttribute('srcset', imgDefault.srcset); }
      } else {
        box.innerHTML = complete ? '<p class="wc-no-matching-variations woocommerce-info">Sorry, no products matched your selection. Please choose a different combination.</p>' : '';
        idInput.value = '0';
        button.classList.add('disabled');
        button.classList.toggle('wc-variation-selection-needed', !complete);
        wrap.classList.add('woocommerce-variation-add-to-cart-disabled');
        wrap.classList.remove('woocommerce-variation-add-to-cart-enabled');
        if (sku) sku.textContent = skuDefault;
        if (img && imgDefault) { img.setAttribute('src', imgDefault.src); if (imgDefault.srcset) img.setAttribute('srcset', imgDefault.srcset); }
      }
    }
    selects.forEach(function (s) { s.addEventListener('change', update); });
    if (reset) reset.addEventListener('click', function (e) { e.preventDefault(); selects.forEach(function (s) { s.value = ''; }); update(); });
    // Without a full choice the button explains instead of submitting.
    form.addEventListener('submit', function (e) {
      if (button.classList.contains('disabled')) {
        e.preventDefault();
        window.alert(button.classList.contains('wc-variation-is-unavailable') ? 'Sorry, this product is unavailable. Please choose a different combination.' : 'Please select some product options before adding this product to your cart.');
      }
    });
    update();
  }
  function start() { Array.prototype.forEach.call(document.querySelectorAll('form.variations_form'), init); }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start();
})();

// Archive "Add to cart" without a page load (WooCommerce add-to-cart.js): posts the loop form with
// ajax=1, updates the header count and shows "View cart" next to the button.
(function () {
  document.addEventListener('submit', function (e) {
    var form = e.target;
    if (!form.matches || !form.matches('form.loop-add-to-cart')) return;
    e.preventDefault();
    var button = form.querySelector('button');
    var body = new URLSearchParams(new FormData(form));
    body.set('ajax', '1');
    button.classList.add('loading');
    fetch(form.action, { method: 'POST', body: body, credentials: 'same-origin', headers: { 'Accept': 'application/json' } })
      .then(function (r) { return r.json(); })
      .then(function (r) {
        button.classList.remove('loading');
        if (!r.ok) { window.location.href = form.closest('li') && form.closest('li').querySelector('a') ? form.closest('li').querySelector('a').href : window.location.href; return; }
        button.classList.add('added');
        if (!form.querySelector('.added_to_cart')) {
          var a = document.createElement('a');
          a.href = r.cart_url; a.className = 'added_to_cart wc-forward'; a.title = 'View cart'; a.textContent = 'View cart';
          form.appendChild(a);
        }
        Array.prototype.forEach.call(document.querySelectorAll('.cart-contents .count'), function (c) { c.textContent = r.count; });
        document.body.dispatchEvent(new CustomEvent('added_to_cart', { detail: r }));
      })
      .catch(function () { button.classList.remove('loading'); form.submit(); });
  });
})();

// Shipping choice (WooCommerce updates totals by ajax): on the cart the form is sent, on the checkout the
// choice is saved and the page reloads with the new totals; the billing fields keep what was typed.
(function () {
  document.addEventListener('change', function (e) {
    var r = e.target;
    if (!r.matches || !r.matches('input.shipping_method')) return;
    var cartForm = r.closest('form.shipping-choice');
    if (cartForm) { cartForm.submit(); return; }
    var checkout = r.closest('form.checkout');
    if (!checkout) return;
    var url = checkout.getAttribute('action').replace(/\/shop\/checkout$/, '/shop/cart/shipping');
    var body = new URLSearchParams({ shipping_method: r.value, from: 'checkout' });
    try { sessionStorage.setItem('bs_checkout_form', JSON.stringify(Object.fromEntries(new FormData(checkout)))); } catch (err) { /* private mode */ }
    fetch(url, { method: 'POST', body: body, credentials: 'same-origin', redirect: 'manual' }).then(function () { window.location.reload(); });
  });
  // Put back what the buyer typed before the reload.
  var checkout = document.querySelector('form.checkout');
  if (!checkout) return;
  var saved = null;
  try { saved = JSON.parse(sessionStorage.getItem('bs_checkout_form') || 'null'); sessionStorage.removeItem('bs_checkout_form'); } catch (err) { saved = null; }
  if (!saved) return;
  Object.keys(saved).forEach(function (k) {
    if (k === 'shipping_method' || k === 'payment_method') return;
    var el = checkout.querySelector('[name="' + k + '"]');
    if (el && el.type !== 'radio' && el.type !== 'checkbox') el.value = saved[k];
  });
})();

// Checkout like woocommerce checkout.js: the coupon form opens from the notice link; only the chosen
// payment method shows its description. Without JavaScript both stay visible.
(function () {
  function start() {
    var coupon = document.querySelector('form.checkout_coupon');
    var link = document.querySelector('.woocommerce-form-coupon-toggle .showcoupon');
    if (coupon && link) {
      if (!coupon.querySelector('.woocommerce-error')) coupon.style.display = 'none';
      link.addEventListener('click', function (e) {
        e.preventDefault();
        var open = coupon.style.display === 'none';
        coupon.style.display = open ? '' : 'none';
        if (open) { var f = coupon.querySelector('input[name=coupon_code]'); if (f) f.focus(); }
      });
    }
    var radios = document.querySelectorAll('.wc_payment_methods input[name=payment_method]');
    function boxes() {
      Array.prototype.forEach.call(radios, function (r) {
        var box = r.closest('li') && r.closest('li').querySelector('.payment_box');
        if (box) box.style.display = r.checked ? '' : 'none';
      });
    }
    Array.prototype.forEach.call(radios, function (r) { r.addEventListener('change', boxes); });
    if (radios.length) boxes();
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start();
})();
