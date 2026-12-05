// d8 --allow-natives-syntax --always-sparkplug crash.js: `inner` runs as Sparkplug
// baseline code (generated at run time), then aborts through a runtime call.
function inner(x) {
  if (x > 2) %AbortJS("ldb crash test: x=" + x);
  return x + 1;
}
function outer(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += inner(i);
  return s;
}
print("outer(2) = " + outer(2));
outer(5);
