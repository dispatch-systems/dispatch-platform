"""Export public address points only, with no ownership, parcel or account fields."""

import argparse
import csv
import json
import subprocess
from pathlib import Path
from urllib.parse import urlencode

# URL, state, object id, house number, street parts, locality, ZIP, unit fields, filter.
SOURCES = {
    "allentown": (
        "https://gisportal.allentownpa.gov/server/rest/services/CityAddresses/MapServer/3",
        "PA", "OBJECTID", "HOUSE_NUM", "PRE_DIR ST_NAME ST_TYPE SUF_DIR", "CITY", "ZIP",
        "UNIT", "LIFECYCLESTATUS = 'CURRENT'",
    ),
    "washoe": (
        "https://gis.washoecounty.us/arcgis/rest/services/Accela/AccelaRegionalXAPO/MapServer/0",
        "NV", "OBJECTID_1", "StreetNum StNumSuf", "StDirPre Street StType StDirSuf",
        "City", "Zip", "Unit", "1=1",
    ),
    "honolulu": (
        "https://services.arcgis.com/tNJpAOha4mODLkXz/arcgis/rest/services/Cadastral_2020/FeatureServer/3",
        "HI", "objectid", "full_number", "streetname", "city", "zip",
        "suite secondary_address_designator secondary_address_number", "1=1",
    ),
    "philadelphia": (
        "https://services.arcgis.com/fLeGjb7u4uXqeF9q/arcgis/rest/services/AIS_Address_Points/FeatureServer/0",
        "PA", "objectid", "address_full", "street_predir street_name street_suffix street_postdir",
        None, "zip_code", "unit_type unit_num", "geocode_type IN ('pwd_parcel','dor_parcel','rooftop')",
    ),
}


def points(source, bounds):
    url, state, key, number, street, city, zipcode, units, where = SOURCES[source]
    fields = " ".join([key, number, street, city or "", zipcode, units]).split()
    params = dict(f="json", where=where, outFields=",".join(fields), orderByFields=key,
                  outSR=4326, returnGeometry="true", resultRecordCount=1000)
    if bounds:
        params.update(geometry=",".join(map(str, bounds)), geometryType="esriGeometryEnvelope",
                      inSR=4326, spatialRel="esriSpatialRelIntersects")
    offset = 0
    last = -1
    while True:
        query = urlencode(dict(params, resultOffset=offset))
        data = json.loads(subprocess.check_output([
            "curl", "-qfsS", "--retry", "2", "--max-time", "90", url + "/query?" + query,
        ]))
        if "features" not in data:
            raise ValueError(data.get("error", "Invalid address layer"))
        for item in data["features"]:
            a = item["attributes"]
            if a[key] <= last:
                raise ValueError("Address pages overlap")
            last = a[key]
            point = item.get("geometry")
            if not point:
                continue

            def join(names, sep=" "):
                return sep.join(str(a[k]).strip() for k in names.split() if a[k])

            locality = str(a[city] or "").split("/")[0].strip() if city else "Philadelphia"
            yield (point["x"], point["y"], join(number, ""), join(street), locality,
                   state, a[zipcode], int(bool(join(units))))
        if not data.get("exceededTransferLimit"):
            break
        if not data["features"]:
            raise ValueError("Incomplete address layer")
        offset += len(data["features"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", choices=SOURCES)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--bbox", type=float, nargs=4, metavar=("WEST", "SOUTH", "EAST", "NORTH"))
    args = parser.parse_args()
    temp = args.output.with_suffix(".partial")
    with temp.open("w", newline="") as file:
        writer = csv.writer(file)
        writer.writerow(["longitude", "latitude", "number", "street", "city", "state", "zip", "has_unit"])
        writer.writerows(points(args.source, args.bbox))
    temp.replace(args.output)


if __name__ == "__main__":
    main()
