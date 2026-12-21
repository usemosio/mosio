# Registry fidelity audit: renders the original items the way the platform gallery does and the same items through
# `mosio registry add`, then compares frames (SSIM) and motion timing.
#   1. a sample dir with sample.json {items: [{id, category, geist, du, W, H, vars, bg, x, catdur, webgl}]} (the demo data
#      of each item), gallery.js (the platform gallery's PLAYER) and items/<id>/<id>.html
#   2. node orig.mjs SAMPLE OUT_ORIG CHROME ; mosio-side.sh SAMPLE OUT_MOSIO ; python3 compare.py SAMPLE OUT_ORIG OUT_MOSIO RES
