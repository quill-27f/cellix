"""Prices in cents, by product code. Updated each year from finance's export."""

PRICES = {
    "TEA-01": 450,
    "TEA-02": 520,
    "MUG-01": 1200,
    "POT-01": 3400,
}


def price(code):
    return PRICES[code]
