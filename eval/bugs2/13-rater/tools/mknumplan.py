#!/usr/bin/env python3
"""Generate src/numplan_table.cpp: the numbering plan (prefix -> zone) used
for rating, and the country list used for roaming.

Usage: tools/mknumplan.py > src/numplan_table.cpp

German geographic area codes: the large cities are listed by hand; the
remaining codes are drawn from the free blocks of the plan with a fixed
seed, so the output is the same on every run.
"""
import random

ZONES = ["unknown", "national", "mobile", "freephone", "shared", "premium",
         "personal", "eu1", "eu2", "world1", "world2", "world3", "world4",
         "satellite"]

CITIES = [
    ("30", "Berlin"), ("40", "Hamburg"), ("69", "Frankfurt am Main"),
    ("89", "Muenchen"), ("201", "Essen"), ("211", "Duesseldorf"),
    ("221", "Koeln"), ("228", "Bonn"), ("231", "Dortmund"),
    ("234", "Bochum"), ("241", "Aachen"), ("251", "Muenster"),
    ("261", "Koblenz"), ("271", "Siegen"), ("281", "Wesel"),
    ("291", "Meschede"), ("331", "Potsdam"), ("335", "Frankfurt (Oder)"),
    ("340", "Dessau"), ("341", "Leipzig"), ("345", "Halle (Saale)"),
    ("351", "Dresden"), ("355", "Cottbus"), ("361", "Erfurt"),
    ("365", "Gera"), ("371", "Chemnitz"), ("375", "Zwickau"),
    ("381", "Rostock"), ("385", "Schwerin"), ("391", "Magdeburg"),
    ("395", "Neubrandenburg"), ("421", "Bremen"), ("431", "Kiel"),
    ("441", "Oldenburg"), ("451", "Luebeck"), ("461", "Flensburg"),
    ("471", "Bremerhaven"), ("481", "Heide"), ("491", "Leer"),
    ("511", "Hannover"), ("521", "Bielefeld"), ("531", "Braunschweig"),
    ("541", "Osnabrueck"), ("551", "Goettingen"), ("561", "Kassel"),
    ("571", "Minden"), ("581", "Uelzen"), ("591", "Lingen"),
    ("611", "Wiesbaden"), ("621", "Mannheim"), ("631", "Kaiserslautern"),
    ("641", "Giessen"), ("651", "Trier"), ("661", "Fulda"),
    ("671", "Bad Kreuznach"), ("681", "Saarbruecken"), ("711", "Stuttgart"),
    ("721", "Karlsruhe"), ("731", "Ulm"), ("741", "Rottweil"),
    ("751", "Ravensburg"), ("761", "Freiburg"), ("771", "Donaueschingen"),
    ("781", "Offenburg"), ("791", "Schwaebisch Hall"), ("821", "Augsburg"),
    ("831", "Kempten"), ("841", "Ingolstadt"), ("851", "Passau"),
    ("861", "Traunstein"), ("871", "Landshut"), ("881", "Weilheim"),
    ("906", "Donauwoerth"), ("911", "Nuernberg"), ("921", "Bayreuth"),
    ("931", "Wuerzburg"), ("941", "Regensburg"), ("951", "Bamberg"),
    ("961", "Weiden"), ("971", "Bad Kissingen"), ("981", "Ansbach"),
    ("991", "Deggendorf"),
]

TOWN_HEAD = ["Alt", "Neu", "Ober", "Unter", "Gross", "Klein", "Wald", "Berg",
             "Stein", "Muehl", "Hohen", "Kirch", "Rosen", "Linden", "Eichen",
             "Burg", "Wester", "Oster", "Nieder", "Hoch", "Schoen", "Bruck",
             "Wolfs", "Falken", "Hasel", "Erlen", "Birken", "Sand", "Weiden",
             "Mark"]
TOWN_TAIL = ["dorf", "feld", "hausen", "heim", "bach", "berg", "burg", "stadt",
             "au", "rode", "tal", "hagen", "kirchen", "ingen", "walde", "stedt",
             "brueck", "furt", "weiler", "hof"]

DE_SPECIAL = [
    ("1511", "mobile", 4, "Mobile (D1)"), ("1512", "mobile", 4, "Mobile (D1)"),
    ("1514", "mobile", 4, "Mobile (D1)"), ("1515", "mobile", 4, "Mobile (D1)"),
    ("1516", "mobile", 4, "Mobile (D1)"), ("1517", "mobile", 4, "Mobile (D1)"),
    ("1520", "mobile", 4, "Mobile (D2)"), ("1521", "mobile", 4, "Mobile (D2)"),
    ("1522", "mobile", 4, "Mobile (D2)"), ("1523", "mobile", 4, "Mobile (D2)"),
    ("1525", "mobile", 4, "Mobile (D2)"), ("1526", "mobile", 4, "Mobile (D2)"),
    ("1529", "mobile", 4, "Mobile (D2)"), ("155", "mobile", 3, "Mobile (E2)"),
    ("157", "mobile", 3, "Mobile (E2)"), ("159", "mobile", 3, "Mobile (E2)"),
    ("160", "mobile", 3, "Mobile (D1)"), ("162", "mobile", 3, "Mobile (D2)"),
    ("163", "mobile", 3, "Mobile (E2)"), ("170", "mobile", 3, "Mobile (D1)"),
    ("171", "mobile", 3, "Mobile (D1)"), ("172", "mobile", 3, "Mobile (D2)"),
    ("173", "mobile", 3, "Mobile (D2)"), ("174", "mobile", 3, "Mobile (D2)"),
    ("175", "mobile", 3, "Mobile (D1)"), ("176", "mobile", 3, "Mobile (E2)"),
    ("177", "mobile", 3, "Mobile (E1)"), ("178", "mobile", 3, "Mobile (E1)"),
    ("179", "mobile", 3, "Mobile (E2)"),
    ("800", "freephone", 3, "Freephone"), ("116", "freephone", 3, "Harmonised service"),
    ("1801", "shared", 4, "Shared cost"), ("1802", "shared", 4, "Shared cost"),
    ("1803", "shared", 4, "Shared cost"), ("1804", "shared", 4, "Shared cost"),
    ("1805", "shared", 4, "Shared cost"), ("1806", "shared", 4, "Shared cost"),
    ("1807", "shared", 4, "Shared cost"),
    ("137", "premium", 3, "Televoting"), ("118", "premium", 3, "Directory enquiries"),
    ("9001", "premium", 4, "Premium information"), ("9003", "premium", 4, "Premium entertainment"),
    ("9005", "premium", 4, "Premium other"),
    ("32", "national", 2, "National subscriber"), ("700", "personal", 3, "Personal number"),
]

# country code, ISO, name, zone, roam like at home (EU/EEA)
COUNTRIES = [
    ("1", "US", "United States / Canada", "world1", False),
    ("7", "RU", "Russia / Kazakhstan", "world2", False),
    ("20", "EG", "Egypt", "world3", False), ("27", "ZA", "South Africa", "world3", False),
    ("30", "GR", "Greece", "eu2", True), ("31", "NL", "Netherlands", "eu1", True),
    ("32", "BE", "Belgium", "eu1", True), ("33", "FR", "France", "eu1", True),
    ("34", "ES", "Spain", "eu1", True), ("36", "HU", "Hungary", "eu2", True),
    ("39", "IT", "Italy", "eu1", True), ("40", "RO", "Romania", "eu2", True),
    ("41", "CH", "Switzerland", "eu1", False), ("43", "AT", "Austria", "eu1", True),
    ("44", "GB", "United Kingdom", "eu1", False), ("45", "DK", "Denmark", "eu1", True),
    ("46", "SE", "Sweden", "eu1", True), ("47", "NO", "Norway", "eu1", True),
    ("48", "PL", "Poland", "eu1", True), ("51", "PE", "Peru", "world3", False),
    ("52", "MX", "Mexico", "world2", False), ("53", "CU", "Cuba", "world4", False),
    ("54", "AR", "Argentina", "world3", False), ("55", "BR", "Brazil", "world2", False),
    ("56", "CL", "Chile", "world3", False), ("57", "CO", "Colombia", "world3", False),
    ("58", "VE", "Venezuela", "world3", False), ("60", "MY", "Malaysia", "world2", False),
    ("61", "AU", "Australia", "world1", False), ("62", "ID", "Indonesia", "world2", False),
    ("63", "PH", "Philippines", "world3", False), ("64", "NZ", "New Zealand", "world1", False),
    ("65", "SG", "Singapore", "world1", False), ("66", "TH", "Thailand", "world2", False),
    ("81", "JP", "Japan", "world1", False), ("82", "KR", "South Korea", "world1", False),
    ("84", "VN", "Vietnam", "world2", False), ("86", "CN", "China", "world1", False),
    ("90", "TR", "Turkey", "world1", False), ("91", "IN", "India", "world2", False),
    ("92", "PK", "Pakistan", "world3", False), ("93", "AF", "Afghanistan", "world4", False),
    ("94", "LK", "Sri Lanka", "world3", False), ("95", "MM", "Myanmar", "world4", False),
    ("98", "IR", "Iran", "world3", False), ("211", "SS", "South Sudan", "world4", False),
    ("212", "MA", "Morocco", "world2", False), ("213", "DZ", "Algeria", "world3", False),
    ("216", "TN", "Tunisia", "world2", False), ("218", "LY", "Libya", "world4", False),
    ("220", "GM", "Gambia", "world4", False), ("221", "SN", "Senegal", "world3", False),
    ("222", "MR", "Mauritania", "world4", False), ("223", "ML", "Mali", "world4", False),
    ("224", "GN", "Guinea", "world4", False), ("225", "CI", "Cote d'Ivoire", "world3", False),
    ("226", "BF", "Burkina Faso", "world4", False), ("227", "NE", "Niger", "world4", False),
    ("228", "TG", "Togo", "world4", False), ("229", "BJ", "Benin", "world4", False),
    ("230", "MU", "Mauritius", "world3", False), ("231", "LR", "Liberia", "world4", False),
    ("232", "SL", "Sierra Leone", "world4", False), ("233", "GH", "Ghana", "world3", False),
    ("234", "NG", "Nigeria", "world3", False), ("235", "TD", "Chad", "world4", False),
    ("236", "CF", "Central African Republic", "world4", False),
    ("237", "CM", "Cameroon", "world3", False), ("238", "CV", "Cape Verde", "world4", False),
    ("239", "ST", "Sao Tome and Principe", "world4", False), ("240", "GQ", "Equatorial Guinea", "world4", False),
    ("241", "GA", "Gabon", "world4", False), ("242", "CG", "Congo", "world4", False),
    ("243", "CD", "DR Congo", "world4", False), ("244", "AO", "Angola", "world3", False),
    ("245", "GW", "Guinea-Bissau", "world4", False), ("248", "SC", "Seychelles", "world4", False),
    ("249", "SD", "Sudan", "world4", False), ("250", "RW", "Rwanda", "world3", False),
    ("251", "ET", "Ethiopia", "world4", False), ("252", "SO", "Somalia", "world4", False),
    ("253", "DJ", "Djibouti", "world4", False), ("254", "KE", "Kenya", "world3", False),
    ("255", "TZ", "Tanzania", "world3", False), ("256", "UG", "Uganda", "world3", False),
    ("257", "BI", "Burundi", "world4", False), ("258", "MZ", "Mozambique", "world3", False),
    ("260", "ZM", "Zambia", "world3", False), ("261", "MG", "Madagascar", "world4", False),
    ("262", "RE", "Reunion / Mayotte", "eu2", True), ("263", "ZW", "Zimbabwe", "world4", False),
    ("264", "NA", "Namibia", "world3", False), ("265", "MW", "Malawi", "world4", False),
    ("266", "LS", "Lesotho", "world4", False), ("267", "BW", "Botswana", "world3", False),
    ("268", "SZ", "Eswatini", "world4", False), ("269", "KM", "Comoros", "world4", False),
    ("290", "SH", "Saint Helena", "world4", False), ("291", "ER", "Eritrea", "world4", False),
    ("297", "AW", "Aruba", "world3", False), ("298", "FO", "Faroe Islands", "eu2", False),
    ("299", "GL", "Greenland", "world2", False), ("350", "GI", "Gibraltar", "eu2", False),
    ("351", "PT", "Portugal", "eu1", True), ("352", "LU", "Luxembourg", "eu1", True),
    ("353", "IE", "Ireland", "eu1", True), ("354", "IS", "Iceland", "eu2", True),
    ("355", "AL", "Albania", "world1", False), ("356", "MT", "Malta", "eu2", True),
    ("357", "CY", "Cyprus", "eu2", True), ("358", "FI", "Finland", "eu1", True),
    ("359", "BG", "Bulgaria", "eu2", True), ("370", "LT", "Lithuania", "eu2", True),
    ("371", "LV", "Latvia", "eu2", True), ("372", "EE", "Estonia", "eu2", True),
    ("373", "MD", "Moldova", "world1", False), ("374", "AM", "Armenia", "world2", False),
    ("375", "BY", "Belarus", "world2", False), ("376", "AD", "Andorra", "eu2", False),
    ("377", "MC", "Monaco", "eu2", False), ("378", "SM", "San Marino", "eu2", False),
    ("380", "UA", "Ukraine", "world1", False), ("381", "RS", "Serbia", "world1", False),
    ("382", "ME", "Montenegro", "world1", False), ("383", "XK", "Kosovo", "world1", False),
    ("385", "HR", "Croatia", "eu2", True), ("386", "SI", "Slovenia", "eu2", True),
    ("387", "BA", "Bosnia and Herzegovina", "world1", False),
    ("389", "MK", "North Macedonia", "world1", False), ("420", "CZ", "Czech Republic", "eu1", True),
    ("421", "SK", "Slovakia", "eu2", True), ("423", "LI", "Liechtenstein", "eu1", True),
    ("500", "FK", "Falkland Islands", "world4", False), ("501", "BZ", "Belize", "world3", False),
    ("502", "GT", "Guatemala", "world3", False), ("503", "SV", "El Salvador", "world3", False),
    ("504", "HN", "Honduras", "world3", False), ("505", "NI", "Nicaragua", "world3", False),
    ("506", "CR", "Costa Rica", "world3", False), ("507", "PA", "Panama", "world3", False),
    ("509", "HT", "Haiti", "world4", False), ("590", "GP", "Guadeloupe", "eu2", True),
    ("591", "BO", "Bolivia", "world3", False), ("592", "GY", "Guyana", "world4", False),
    ("593", "EC", "Ecuador", "world3", False), ("594", "GF", "French Guiana", "eu2", True),
    ("595", "PY", "Paraguay", "world3", False), ("596", "MQ", "Martinique", "eu2", True),
    ("597", "SR", "Suriname", "world4", False), ("598", "UY", "Uruguay", "world3", False),
    ("599", "CW", "Curacao", "world3", False), ("670", "TL", "Timor-Leste", "world4", False),
    ("673", "BN", "Brunei", "world3", False), ("674", "NR", "Nauru", "world4", False),
    ("675", "PG", "Papua New Guinea", "world4", False), ("676", "TO", "Tonga", "world4", False),
    ("677", "SB", "Solomon Islands", "world4", False), ("678", "VU", "Vanuatu", "world4", False),
    ("679", "FJ", "Fiji", "world4", False), ("680", "PW", "Palau", "world4", False),
    ("682", "CK", "Cook Islands", "world4", False), ("685", "WS", "Samoa", "world4", False),
    ("686", "KI", "Kiribati", "world4", False), ("687", "NC", "New Caledonia", "world4", False),
    ("689", "PF", "French Polynesia", "world4", False), ("691", "FM", "Micronesia", "world4", False),
    ("692", "MH", "Marshall Islands", "world4", False), ("850", "KP", "North Korea", "world4", False),
    ("852", "HK", "Hong Kong", "world1", False), ("853", "MO", "Macau", "world2", False),
    ("855", "KH", "Cambodia", "world3", False), ("856", "LA", "Laos", "world3", False),
    ("880", "BD", "Bangladesh", "world3", False), ("886", "TW", "Taiwan", "world1", False),
    ("960", "MV", "Maldives", "world4", False), ("961", "LB", "Lebanon", "world3", False),
    ("962", "JO", "Jordan", "world3", False), ("963", "SY", "Syria", "world4", False),
    ("964", "IQ", "Iraq", "world3", False), ("965", "KW", "Kuwait", "world2", False),
    ("966", "SA", "Saudi Arabia", "world2", False), ("967", "YE", "Yemen", "world4", False),
    ("968", "OM", "Oman", "world3", False), ("970", "PS", "Palestine", "world3", False),
    ("971", "AE", "United Arab Emirates", "world2", False), ("972", "IL", "Israel", "world1", False),
    ("973", "BH", "Bahrain", "world2", False), ("974", "QA", "Qatar", "world2", False),
    ("975", "BT", "Bhutan", "world4", False), ("976", "MN", "Mongolia", "world3", False),
    ("977", "NP", "Nepal", "world3", False), ("992", "TJ", "Tajikistan", "world3", False),
    ("993", "TM", "Turkmenistan", "world4", False), ("994", "AZ", "Azerbaijan", "world2", False),
    ("995", "GE", "Georgia", "world2", False), ("996", "KG", "Kyrgyzstan", "world3", False),
    ("998", "UZ", "Uzbekistan", "world3", False),
]

# Mobile ranges abroad that are charged in a higher zone than the fixed network.
MOBILE_ABROAD = {
    "31": (["6"], "eu2"), "32": (["46", "47", "48", "49"], "eu2"),
    "33": (["6", "7"], "eu2"), "34": (["6", "7"], "eu2"),
    "39": (["31", "32", "33", "34", "35", "36", "37", "38", "39"], "eu2"),
    "41": (["75", "76", "77", "78", "79"], "world1"),
    "43": (["650", "660", "664", "676", "680", "681", "688", "699"], "eu2"),
    "44": (["71", "72", "73", "74", "75", "77", "78", "79"], "eu2"),
    "45": (["2", "30", "31", "40", "41", "42", "50", "51", "52", "53"], "eu2"),
    "46": (["70", "72", "73", "76", "79"], "eu2"),
    "47": (["4", "9"], "eu2"),
    "48": (["50", "51", "53", "57", "60", "66", "69", "72", "73", "78", "79", "88"], "eu2"),
    "351": (["91", "92", "93", "96"], "eu2"), "352": (["621", "661", "691"], "eu2"),
    "353": (["83", "85", "86", "87", "89"], "eu2"),
    "358": (["40", "41", "42", "44", "45", "46", "50"], "eu2"),
    "420": (["60", "70", "72", "73", "77", "79"], "eu2"),
    "90": (["50", "53", "54", "55"], "world2"),
    "61": (["4"], "world2"), "81": (["70", "80", "90"], "world2"),
    "86": (["13", "15", "17", "18", "19"], "world2"),
    "7": (["9"], "world3"), "20": (["10", "11", "12", "15"], "world4"),
    "212": (["6", "7"], "world3"), "216": (["2", "5", "9"], "world3"),
    "972": (["50", "52", "53", "54", "55", "58"], "world2"),
}

NANP_SPECIAL = [
    ("242", "Bahamas", "world3"), ("246", "Barbados", "world3"), ("264", "Anguilla", "world3"),
    ("268", "Antigua and Barbuda", "world3"), ("284", "British Virgin Islands", "world3"),
    ("340", "US Virgin Islands", "world1"), ("345", "Cayman Islands", "world3"),
    ("441", "Bermuda", "world3"), ("473", "Grenada", "world3"),
    ("649", "Turks and Caicos", "world3"), ("658", "Jamaica", "world3"),
    ("664", "Montserrat", "world3"), ("670", "Northern Mariana Islands", "world1"),
    ("671", "Guam", "world1"), ("684", "American Samoa", "world1"),
    ("721", "Sint Maarten", "world3"), ("758", "Saint Lucia", "world3"),
    ("767", "Dominica", "world3"), ("784", "Saint Vincent", "world3"),
    ("787", "Puerto Rico", "world1"), ("809", "Dominican Republic", "world3"),
    ("829", "Dominican Republic", "world3"), ("849", "Dominican Republic", "world3"),
    ("868", "Trinidad and Tobago", "world3"), ("869", "Saint Kitts and Nevis", "world3"),
    ("876", "Jamaica", "world3"), ("939", "Puerto Rico", "world1"),
]

SATELLITE = [
    ("870", "Inmarsat"), ("8816", "Iridium"), ("8817", "Iridium"),
    ("8818", "Globalstar"), ("8819", "Globalstar"), ("88213", "Thuraya-net"),
    ("88216", "Thuraya"), ("88234", "Maritime networks"), ("88237", "Aeronautical networks"),
]


def prefix_free_add(codes, code):
    for c in codes:
        if c.startswith(code) or code.startswith(c):
            return False
    codes.add(code)
    return True


def main():
    rnd = random.Random(4917)
    entries = []   # (prefix, zone, cc_len, ndc_len, label)

    taken = {"1"}   # 01x is mobile and service numbers in Germany
    for code, city in CITIES:
        assert prefix_free_add(taken, code), code
        entries.append(("49" + code, "national", 2, len(code), city))

    # Service codes (32, 700, 800, 900x) share digits with geographic blocks;
    # keep the geographic codes clear of them.
    for code in ["32", "700", "800", "900"]:
        taken.add(code)

    names = set()
    want = 520
    attempts = 0
    while sum(1 for e in entries if e[1] == "national") < want and attempts < 100000:
        attempts += 1
        first = rnd.choice("23456789")
        length = rnd.choice([4, 4, 4, 5]) if first in "3" else 4
        code = first + "".join(rnd.choice("0123456789") for _ in range(length - 1))
        if not prefix_free_add(taken, code):
            continue
        while True:
            name = rnd.choice(TOWN_HEAD) + rnd.choice(TOWN_TAIL)
            if rnd.random() < 0.15:
                name = "Bad " + name
            if name not in names:
                names.add(name)
                break
        entries.append(("49" + code, "national", 2, len(code), name))

    entries.append(("49", "national", 2, 0, "Germany"))
    for code, zone, ndc, label in DE_SPECIAL:
        entries.append(("49" + code, zone, 2, ndc, label))

    for cc, iso, name, zone, _eea in COUNTRIES:
        entries.append((cc, zone, len(cc), 0, name))
        if cc in MOBILE_ABROAD:
            prefixes, mzone = MOBILE_ABROAD[cc]
            for p in prefixes:
                entries.append((cc + p, mzone, len(cc), len(p), name + " mobile"))
    for code, name, zone in NANP_SPECIAL:
        entries.append(("1" + code, zone, 1, 3, name))
    for code, name in SATELLITE:
        entries.append((code, "satellite", 3, len(code) - 3, name))

    entries.sort(key=lambda e: e[0])
    seen = set()
    for e in entries:
        assert e[0] not in seen, e
        seen.add(e[0])

    out = []
    out.append("// Generated by tools/mknumplan.py; do not edit.")
    out.append("//")
    out.append("// Numbering plan used for rating: E.164 prefixes (without '+'), sorted,")
    out.append("// with the tariff zone, the length of the country code and of the area or")
    out.append("// network code that follows it (for display), and a label.")
    out.append('#include "numplan.h"')
    out.append("")
    out.append("const PrefixEntry kNumberPlan[] = {")
    for prefix, zone, cc_len, ndc_len, label in entries:
        out.append('    {"%s", Z_%s, %d, %d, "%s"},' % (prefix, zone.upper(), cc_len, ndc_len, label))
    out.append("};")
    out.append("")
    out.append("const size_t kNumberPlanSize = sizeof kNumberPlan / sizeof kNumberPlan[0];")
    out.append("")
    out.append("// Countries a subscriber can roam in.  eea: charged like at home.")
    out.append("const CountryEntry kCountries[] = {")
    for cc, iso, name, zone, eea in sorted(COUNTRIES, key=lambda c: c[1]):
        out.append('    {"%s", "%s", %s},' % (iso, name, "true" if eea else "false"))
    out.append("};")
    out.append("")
    out.append("const size_t kCountryCount = sizeof kCountries / sizeof kCountries[0];")
    print("\n".join(out))


if __name__ == "__main__":
    main()
