# Demo chart

Newport and the approaches to Narragansett Bay, Rhode Island, in CM93 format. Try
it with `make serve CHARTS=demo`.

> [!WARNING]
> Not for navigation. These are not official NOAA ENCs, and they are not updated.

Real CM93 charts are proprietary, so these were made from charts of the US
National Oceanic and Atmospheric Administration (NOAA), downloaded on 2026-12-28.
NOAA [lets anyone use and redistribute them](https://charts.noaa.gov/ENCs/Agreement.shtml).
The current ones are at [charts.noaa.gov](https://charts.noaa.gov/ENCs/ENCs.shtml).

| NOAA chart | Scale | Used as CM93 scale |
|------------|-------|--------------------|
| US3RI1AA | 1:350,000 | Z |
| US4RI1EB | 1:45,000 | D |
| US5PVDDD, US5PVDDE | 1:22,000 | E |

`s57_to_cm93.py` made the files. It converts the objects and attributes most charts
use, and shortens buoy names to their number, as CM93 does. It needs GDAL's Python
bindings:

```bash
python3 demo/s57_to_cm93.py demo US3RI1AA.000=Z US4RI1EB.000=D US5PVDDD.000=E US5PVDDE.000=E
```
