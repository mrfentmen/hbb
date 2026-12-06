//! Zone resolution helpers — the contract's §62 order "job pin → profile
//! zone → base offset" (`cron/jobs.py:1207,1243`), plus the fold probing
//! that holds wall-clock schedules across DST transitions
//! (`cron/jobs.py:1246-1261`).

use chrono::{
    DateTime, Duration, FixedOffset, MappedLocalTime, NaiveDateTime, Offset, TimeZone, Utc,
};
use chrono_tz::Tz;

/// A resolved scheduling zone: an IANA key or the base instant's own frozen
/// offset (the final fallback of the zone-resolution order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Iana(Tz),
    Fixed(FixedOffset),
}

/// One wall-clock resolution of a naive local time: the UTC instant plus the
/// offset that produced it. Both offsets are kept so the caller can render
/// the instant exactly as Python's `fold`-selected aware datetime would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fold {
    pub instant: DateTime<Utc>,
    pub offset: FixedOffset,
}

impl Zone {
    /// The zone's naive wall clock for a UTC instant.
    pub fn naive_from_utc(&self, utc: DateTime<Utc>) -> NaiveDateTime {
        match self {
            Zone::Iana(tz) => utc.with_timezone(tz).naive_local(),
            Zone::Fixed(off) => utc.with_timezone(off).naive_local(),
        }
    }

    /// Wall-clock candidates for a naive local time, indexed by Python's
    /// `fold`: 0 = first occurrence (pre-transition offset), 1 = second
    /// (post-transition). Gap times (spring forward) get zoneinfo's
    /// extrapolated folds: fold 0 = pre-transition offset, fold 1 =
    /// post-transition offset.
    pub fn candidates(&self, naive: NaiveDateTime) -> [Option<Fold>; 2] {
        match self {
            Zone::Fixed(off) => [
                Some(Fold {
                    instant: Utc.from_utc_datetime(&(naive - *off)),
                    offset: *off,
                }),
                None,
            ],
            Zone::Iana(tz) => match naive.and_local_timezone(*tz) {
                MappedLocalTime::Single(dt) => [
                    Some(Fold {
                        instant: dt.with_timezone(&Utc),
                        offset: dt.offset().fix(),
                    }),
                    None,
                ],
                MappedLocalTime::Ambiguous(a, b) => [
                    Some(Fold {
                        instant: a.with_timezone(&Utc),
                        offset: a.offset().fix(),
                    }),
                    Some(Fold {
                        instant: b.with_timezone(&Utc),
                        offset: b.offset().fix(),
                    }),
                ],
                MappedLocalTime::None => {
                    // zoneinfo extrapolates gap times from the offsets either
                    // side of the transition; real gaps are ≤ 1h, so ±2h probes.
                    let pre = (naive - Duration::hours(2))
                        .and_local_timezone(*tz)
                        .earliest()
                        .map(|d| d.offset().fix());
                    let post = (naive + Duration::hours(2))
                        .and_local_timezone(*tz)
                        .earliest()
                        .map(|d| d.offset().fix());
                    match (pre, post) {
                        (Some(pre), Some(post)) => [
                            Some(Fold {
                                instant: Utc.from_utc_datetime(&(naive - pre)),
                                offset: pre,
                            }),
                            Some(Fold {
                                instant: Utc.from_utc_datetime(&(naive - post)),
                                offset: post,
                            }),
                        ],
                        (Some(pre), None) => [
                            Some(Fold {
                                instant: Utc.from_utc_datetime(&(naive - pre)),
                                offset: pre,
                            }),
                            None,
                        ],
                        _ => [None, None],
                    }
                }
            },
        }
    }

    /// Re-attach the zone to an instant, rendered in the zone's offset at
    /// that instant (`cron/jobs.py:1232-1245`).
    pub fn to_fixed(&self, utc: DateTime<Utc>) -> DateTime<FixedOffset> {
        match self {
            Zone::Iana(tz) => utc.with_timezone(tz).fixed_offset(),
            Zone::Fixed(off) => utc.with_timezone(off),
        }
    }
}
