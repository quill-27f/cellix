"""Booking ranges: half-open (start, end) pairs of whole days."""


def merge(ranges):
    """Merge overlapping booking ranges into the fewest ranges covering the same days."""
    merged = []
    for start, end in ranges:
        if merged and start < merged[-1][1]:
            last_start, last_end = merged[-1]
            merged[-1] = (last_start, max(last_end, end))
        else:
            merged.append((start, end))
    return merged


def total_days(ranges):
    """How many distinct days the ranges cover."""
    return sum(end - start for start, end in merge(ranges))
