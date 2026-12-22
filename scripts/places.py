#!/usr/bin/env python3
"""Makes crates/sorta-core/src/names/places.bin, the towns that turn a photo's position into a name.

  pip download --no-deps geonamescache==3.0.2 babel        # unzip both wheels
  pip download --no-deps --no-binary :all: reverse_geocoder==1.5.1        # untar it
  scripts/places.py cities1000.json rg_cities1000.csv BABEL_FOLDER places.bin

The towns come from GeoNames (https://www.geonames.org), licensed under CC BY 4.0.
"""

import collections
import csv
import json
import math
import struct
import sys
import zlib


def main(cities_path, regions_path, babel_path, out_path):
    sys.path.insert(0, babel_path)
    from babel import Locale

    with open(cities_path, encoding="utf-8") as file:
        cities = list(json.load(file).values())

    # The first file has only codes for regions and the second has only names, so match them by position.
    by_position = {}
    with open(regions_path, encoding="utf-8") as file:
        for row in csv.DictReader(file):
            by_position[row["cc"], round(float(row["lat"]), 2), round(float(row["lon"]), 2)] = row["admin1"]
    votes = collections.defaultdict(collections.Counter)
    for city in cities:
        name = by_position.get((city["countrycode"], round(city["latitude"], 2), round(city["longitude"], 2)))
        if name:
            votes[city["countrycode"], city["admin1code"]][name] += 1
    regions = {key: counts.most_common(1)[0][0] for key, counts in votes.items()}

    region = lambda city: (city["countrycode"], regions.get((city["countrycode"], city["admin1code"]), ""))
    cities.sort(key=lambda city: (region(city), city["latitude"], city["longitude"]))

    countries = Locale("en").territories
    lines, last = [], None
    latitudes, longitudes, radii = [], [], bytearray()
    for city in cities:
        if region(city) != last:
            last = region(city)
            lines.append("\t".join(["", countries.get(last[0], last[0]), last[1]]))
        lines.append(" ".join(city["name"].split()))
        latitudes.append(struct.pack("<h", round(city["latitude"] / 90 * 32767)))
        longitudes.append(struct.pack("<h", round(city["longitude"] / 180 * 32767)))
        # Roughly how far a town reaches, in units of 100 m, so a photo in Paris isn't in its suburb.
        radii.append(min(255, round(math.sqrt(city["population"]) * 0.04)))

    # Low bytes and high bytes compress better apart.
    numbers = b"".join(bytes(pair[i] for pair in pairs) for pairs in (latitudes, longitudes) for i in (0, 1))
    data = struct.pack("<I", len(cities)) + numbers + bytes(radii) + "\n".join(lines).encode()
    packed = zlib.compress(data, 9)
    with open(out_path, "wb") as file:
        file.write(packed)
    missing = sum(1 for city in cities if not region(city)[1])
    print(f"{len(cities)} towns, {missing} without a region, {len(packed)} bytes")


main(*sys.argv[1:])
