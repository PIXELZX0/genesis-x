// Runs in every page and frame before their own scripts (a preload script, before
// passkeys.js). A browser driven over WebDriver tells pages so: navigator.webdriver is
// true. This makes it false, as in a browser a person uses, and keeps what it replaces
// looking native: Function.prototype.toString shows the replacements, and those it is
// handed (hide), as the browser's own code. Plain functions, not Proxies, so they act as
// native ones where Proxies differ (.arguments, prototype cycles). Returns hide.
() => {
  'use strict';
  const apply = Reflect.apply;
  const define = Object.defineProperty;
  const describe = Object.getOwnPropertyDescriptor;
  const mapGet = Map.prototype.get;
  const mapSet = Map.prototype.set;
  const weakGet = WeakMap.prototype.get;
  const weakSet = WeakMap.prototype.set;
  const fts = Function.prototype.toString;
  // How this browser prints native functions and getters, e.g. "function max() {\n    [native code]\n}".
  const asNative = apply(fts, Math.max, []);
  const ua = describe(Navigator.prototype, 'userAgent');
  const asNativeGetter = ua && ua.get ? apply(fts, ua.get, []) : asNative.replace('max', 'userAgent');
  // By function in this realm; by source text for another realm's, whose
  // toString is handed this realm's functions (each realm runs this script).
  const byFn = new WeakMap();
  const shown = new Map();
  // Read in the order native functions have them, so own keys list length before name.
  const settle = (fn) => (fn.length, fn.name, fn);
  const hide = (fn, name, getter) => {
    const native = getter ? asNativeGetter.replace('userAgent', name) : asNative.replace('max', name);
    apply(weakSet, byFn, [settle(fn), native]);
    apply(mapSet, shown, [apply(fts, fn, []), native]);
    return fn;
  };
  const toString = {
    toString() {
      const own = apply(weakGet, byFn, [this]);
      if (own !== undefined) return own;
      const s = apply(fts, this, []);
      return apply(mapGet, shown, [s]) ?? s;
    },
  }.toString;
  hide(toString, 'toString');
  define(Function.prototype, 'toString', { ...describe(Function.prototype, 'toString'), value: toString });

  const wd = describe(Navigator.prototype, 'webdriver');
  if (wd && wd.get && navigator.webdriver) {
    const real = wd.get;
    // The browser's getter still runs first, so calls on anything but a navigator throw as before.
    const get = describe({ get webdriver() { apply(real, this, []); return false; } }, 'webdriver').get;
    define(Navigator.prototype, 'webdriver', { ...wd, get: hide(get, 'webdriver', true) });
  }
  return hide;
}
