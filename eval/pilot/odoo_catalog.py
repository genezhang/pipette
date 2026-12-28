"""The invented company: products, partners, policies. Data only; all names are made up."""

SEED = 20250401
TZ = "America/Los_Angeles"
START, END = "2025-04-01", "2026-05-31"      # 14 months; the copy is taken on the evening of the last day
FY_END_MONTH, FY_END_DAY = 4, 30             # fiscal year: 1 May to 30 April

# Months in which something was really closed (see DESCRIPTION for the business reason)
CATEGORY_OFF = ("Snow & Winter", 2025, 7)    # sold nowhere
TEAM_OFF = ("Canada", 2026, 2)               # no confirmed orders
SHOWROOM_OFF = (2026, 1)                     # closed for remodelling: channel without any sale

NV_TAX, GST_TAX = "8.265", "5"

CATEGORIES = ["Tents & Shelter", "Sleeping Gear", "Cook & Fuel", "Packs & Bags", "Climbing & Rope",
              "Snow & Winter", "Lighting & Power", "Hydration"]

# code, name, category, stock unit, standard cost, retail price, wholesale price, purchase unit, supplier, weight
PRODUCTS = [
    ("TNT-101", "Ridgeline 2P Tent", 0, "unit", 92.00, 279.00, 168.00, "unit", "V-ALPEN", 6),
    ("TNT-102", "Ridgeline 4P Tent", 0, "unit", 138.00, 419.00, 252.00, "unit", "V-ALPEN", 4),
    ("TNT-110", "Solo Bivy Shelter", 0, "unit", 41.50, 129.00, 77.50, "unit", "V-ALPEN", 3),
    ("TNT-120", "Trekking Tarp 3x3", 0, "unit", 22.40, 69.00, 41.50, "unit", "V-SUNDA", 4),
    ("TNT-190", "Aluminium Tent Stakes", 0, "unit", 0.62, 2.25, 1.30, "gross", "V-SUNDA", 5),
    ("SLP-201", "Down Bag 20F", 1, "unit", 104.00, 319.00, 191.00, "unit", "V-NORTH", 4),
    ("SLP-202", "Synthetic Bag 35F", 1, "unit", 46.80, 139.00, 84.00, "unit", "V-NORTH", 5),
    ("SLP-210", "Insulated Air Pad", 1, "unit", 38.20, 119.00, 71.50, "pack6", "V-SUNDA", 6),
    ("SLP-220", "Camp Pillow", 1, "unit", 8.90, 29.00, 17.40, "dozen", "V-SUNDA", 6),
    ("COK-301", "Pocket Stove", 2, "unit", 17.60, 54.00, 32.50, "dozen", "V-EMBER", 7),
    ("COK-302", "Two-burner Camp Stove", 2, "unit", 48.75, 149.00, 89.50, "unit", "V-EMBER", 3),
    ("COK-310", "Fuel Canister 230g", 2, "unit", 2.95, 8.50, 5.10, "case24", "V-EMBER", 12),
    ("COK-320", "Titanium Mug 450ml", 2, "unit", 9.80, 34.00, 20.50, "dozen", "V-SUNDA", 6),
    ("COK-330", "Nesting Cookset", 2, "unit", 21.30, 64.00, 38.50, "pack6", "V-SUNDA", 5),
    ("PCK-401", "Traverse 65L Pack", 3, "unit", 84.00, 249.00, 149.00, "unit", "V-ALPEN", 5),
    ("PCK-402", "Daybreak 22L Pack", 3, "unit", 29.90, 89.00, 53.50, "pack6", "V-SUNDA", 8),
    ("PCK-410", "Dry Bag 20L", 3, "unit", 7.40, 24.00, 14.50, "dozen", "V-SUNDA", 7),
    ("PCK-420", "Rain Cover M", 3, "unit", 5.20, 18.00, 10.80, "dozen", "V-SUNDA", 5),
    ("CLB-501", "Accessory Cord 6mm", 4, "ft", 0.21, 0.70, 0.42, "spool300", "V-FELSN", 7),
    ("CLB-502", "Dynamic Rope 9.8mm", 4, "ft", 0.74, 1.95, 1.20, "spool600", "V-FELSN", 5),
    ("CLB-510", "Locking Carabiner", 4, "unit", 5.10, 15.50, 9.30, "dozen", "V-FELSN", 8),
    ("CLB-520", "Climbing Harness", 4, "unit", 24.60, 74.00, 44.50, "unit", "V-FELSN", 4),
    ("SNW-601", "Trail Snowshoes 25in", 5, "unit", 57.00, 169.00, 101.00, "unit", "V-NORTH", 6),
    ("SNW-602", "Avalanche Shovel", 5, "unit", 18.40, 59.00, 35.50, "pack6", "V-NORTH", 5),
    ("SNW-610", "Microspikes", 5, "unit", 16.90, 49.00, 29.50, "dozen", "V-NORTH", 7),
    ("SNW-620", "Hand Warmers Pair", 5, "unit", 0.48, 1.75, 1.05, "case24", "V-NORTH", 10),
    ("LGT-701", "Headlamp 400lm", 6, "unit", 13.70, 44.00, 26.50, "dozen", "V-BRITE", 9),
    ("LGT-702", "Camp Lantern", 6, "unit", 18.20, 54.00, 32.50, "pack6", "V-BRITE", 6),
    ("LGT-710", "Folding Solar Panel 21W", 6, "unit", 34.50, 99.00, 59.50, "unit", "V-BRITE", 4),
    ("LGT-720", "Power Bank 20Ah", 6, "unit", 19.90, 59.00, 35.50, "unit", "V-BRITE", 5),
    ("HYD-801", "Squeeze Filter", 7, "unit", 14.30, 42.00, 25.00, "dozen", "V-BRITE", 9),
    ("HYD-802", "Steel Bottle 32oz", 7, "unit", 9.60, 32.00, 19.20, "dozen", "V-SUNDA", 9),
    ("HYD-803", "Reservoir 2L", 7, "unit", 11.10, 35.00, 21.00, "dozen", "V-SUNDA", 7),
    ("HYD-810", "Purification Tablets", 7, "unit", 2.70, 9.50, 5.70, "case24", "V-BRITE", 9),
]
SERVICES = [
    ("SRV-901", "Gear Repair (hour)", 48.00),
    ("SRV-902", "Store Display Setup", 350.00),
    ("SRV-903", "Freight Charge", 45.00),
]
UOMS = {"unit": ("Units", 1), "pack6": ("Pack of 6", 6), "dozen": ("Dozens", 12), "case24": ("Case of 24", 24),
        "gross": ("Gross (144)", 144), "ft": ("ft", 1), "spool300": ("Spool of 300 ft", 300),
        "spool600": ("Spool of 600 ft", 600)}

SUPPLIERS = {  # code: name, currency, country, lead days, terms
    "V-ALPEN": ("Alpenrand Zeltbau GmbH", "EUR", "DE", 21, 30),
    "V-FELSN": ("Felsnadel Seile AG", "EUR", "DE", 18, 30),
    "V-SUNDA": ("Sunda Outdoor Manufacturing", "USD", "ID", 28, 30),
    "V-NORTH": ("Northfork Down & Snow Inc.", "USD", "US", 12, 30),
    "V-EMBER": ("Ember & Flint Stoves LLC", "USD", "US", 9, 15),
    "V-BRITE": ("Britelight Devices Co.", "USD", "US", 10, 30),
}
SERVICE_VENDORS = {  # name: account code, monthly low, high, day the bill usually arrives
    "Truckee River Properties": ("631000", 3400, 3400, 1),
    "Great Basin Power & Water": ("642000", 480, 950, 9),
    "Copperline Telecom": ("641000", 410, 445, 6),
    "Sagebrush Creative Agency": ("673000", 800, 2500, 18),
    "Pioneer Freight Lines": ("652000", 900, 2100, 25),
    "Ledger & Quill CPAs": ("621000", 700, 1300, 14),
    "Hightower Software Hosting": ("654000", 640, 690, 3),
}

STATES_WEST = ["CA", "OR", "WA", "NV", "UT", "ID", "AZ", "CO", "MT"]
STATES_EAST = ["NY", "VT", "NH", "ME", "MA", "PA", "VA", "NC", "TN", "GA", "OH", "MI"]
PROVINCES = ["BC", "AB", "ON", "QC"]

SHOP_A = ["Granite", "Blue Heron", "Lost Lake", "Cedar", "Summit", "Three Forks", "Wild Iris", "Osprey", "High Mesa",
          "Copper Creek", "Stonefly", "North Star", "Juniper", "Red Fox", "Glacier", "Pinecone", "Windward", "Elk Run",
          "Bearpaw", "Hollow Oak", "Silver Birch", "Moss & Fern", "Timberline", "Larkspur", "Raven Rock"]
SHOP_B = ["Outfitters", "Mountain Shop", "Gear Exchange", "Trading Post", "Sports", "Alpine", "Adventure Co.",
          "Camp Supply", "Paddle & Pack", "Expeditions"]
FIRST = ["Ana", "Ben", "Carla", "Dev", "Elena", "Femi", "Grace", "Hiro", "Ines", "Jonas", "Kira", "Leo", "Maya", "Nils",
         "Olga", "Priya", "Quinn", "Rosa", "Sam", "Tara", "Uma", "Viktor", "Wendy", "Yusuf", "Zoe"]
LAST = ["Abbott", "Bishop", "Castillo", "Dietrich", "Ekwueme", "Fontaine", "Garner", "Hollis", "Ito", "Jansen", "Kowalski",
        "Lindqvist", "Moreno", "Novak", "Okafor", "Pereira", "Quigley", "Rasmussen", "Sorensen", "Tanaka", "Underhill",
        "Vargas", "Whitaker", "Yamada", "Zeller"]
SALESPEOPLE = {"Wholesale West": ["Dana Whitlock", "Marcus Oyelaran"], "Wholesale East": ["Priscilla Venn", "Theo Marchetti"],
               "Canada": ["Simone Gagnon"], "Online Store": ["Webshop"]}

# seasonality of demand by calendar month
SEASON = {1: .75, 2: .8, 3: .95, 4: 1.05, 5: 1.25, 6: 1.35, 7: 1.3, 8: 1.15, 9: .95, 10: .9, 11: 1.1, 12: 1.2}
SNOW_SEASON = {1: 2.2, 2: 1.8, 3: 1.0, 4: .3, 5: .15, 6: .1, 7: 0, 8: .15, 9: .6, 10: 1.6, 11: 2.4, 12: 2.8}

# quotations per week at season 1.0
RATE_PER_WEEK = {"Wholesale West": 7.0, "Wholesale East": 6.5, "Canada": 4.0, "Online Store": 16.0}


def weekly(p):
    """Rough weekly demand for a product in stock units at season 1.0, from the rates above."""
    w, cost = p[9], p[4]
    return w * (64 if p[3] == "ft" else 15 if cost < 5 else 3.4 if cost < 20 else 1.9 if cost <= 80 else .8)
