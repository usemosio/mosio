# indonesia-map: shape data

The province shapes inside `indonesia-map.js` (the block between `/*DATA*/` and `/*END*/`) are generated, not drawn by hand.

| | |
|---|---|
| Source | Natural Earth, *Admin 1 - States, Provinces*, scale 1:10m (`ne_10m_admin_1_states_provinces`) |
| Licence | Public domain (naturalearthdata.com/about/terms-of-use) |
| Version | natural-earth-vector 5.2.0 (the GeoJSON release, file `geojson/ne_10m_admin_1_states_provinces.geojson`) |
| Selection | features with `iso_a2 = ID`: 33 provinces, ids from the `iso_3166_2` field (ISO 3166-2:ID, e.g. `ID-JK`, `ID-JI`, `ID-PA`) |
| Generator | `scripts/gen-indonesia-map.mjs`, plain Node, no dependencies |

Regenerate it (in a sandbox, like every other build step):
```sh
curl -sSLO https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_admin_1_states_provinces.geojson
node scripts/gen-indonesia-map.mjs ne_10m_admin_1_states_provinces.geojson
```

## Simplification
- Only the outer ring of every polygon is kept (no lakes or holes).
- Projection: equirectangular, longitude 94.8 to 141.2 and latitude 6.2 to -11.2 mapped to a 1000 x 375 viewBox (Indonesia sits on the equator, so the stretch is small). One unit is about 0.046 degrees.
- Douglas-Peucker with a tolerance of 0.04 degrees (about 4 km), run per ring.
- Islands under 0.012 square degrees (about 150 km2) are dropped, except the largest ring of each province, so the 33 provinces are always present; many small islands of Kepulauan Riau and Maluku are gone.
- Coordinates are rounded to 0.1 unit. One path per island; the label point is the area centroid of the province's largest ring.

## Limits
- The data has the 33 provinces of the Natural Earth release. Provinces created in Papua in 2022 (ISO 3166-2:ID `ID-PE`, `ID-PS`, `ID-PT`, `ID-PD`) and North Kalimantan (`ID-KU`) are not separate shapes; their land is inside `ID-PA`, `ID-PB` and `ID-KI`. Asking for one of them throws `E_PRIM_VAR`.
- Borders follow Natural Earth's depiction. The simplified shapes are for motion graphics, not for measuring.
