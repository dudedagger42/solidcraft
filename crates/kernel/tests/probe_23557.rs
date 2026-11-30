//! Probe for #23557: a top-loop fillet bigger than the corner rounds.

use solidcore_record::{Loop2, Plane, Region2, Seg2, Vec2, Vec3};
use solidcraft_kernel::{Body, extrude, fillet, tangent_chain};

fn report(name: &str, body: &Body, pick: Vec3, r: f64) {
    let chain = tangent_chain(body, &[pick]);
    println!("PROBE {name} chain: {:?}", chain.as_ref().map(|c| c.len()));
    for (label, edges) in [("pick", vec![pick]), ("chain", chain.unwrap_or_default())] {
        match fillet(body, &edges, r) {
            Ok(b) => println!("PROBE {name} {label} r {r}: OK valid={:?}", b.validity()),
            Err(e) => println!("PROBE {name} {label} r {r}: ERR {e}"),
        }
    }
}

#[test]
fn probe_23557_suite_case() {
    let segs = vec![
        Seg2::Arc { center: Vec2::new(3.793331974064765, 3.604209267955896), radius: 1.2443041161967636, start: 0.35288874141693444, sweep: 0.7125845614355646 },
        Seg2::Line { a: Vec2::new(4.395687299739265, 4.692997950490655), b: Vec2::new(1.6546357328951227, 6.209441899368946) },
        Seg2::Arc { center: Vec2::new(1.0522804072206227, 5.120653216834188), radius: 1.2443041161967636, start: 1.065473302852499, sweep: 0.7356079867489789 },
        Seg2::Line { a: Vec2::new(0.7682618047946146, 6.33210943439229), b: Vec2::new(-3.457646823082678, 5.341370648232111) },
        Seg2::Arc { center: Vec2::new(-3.17362822065667, 4.129914430674008), radius: 1.2443041161967636, start: 1.8010812896014778, sweep: 0.7993677233097013 },
        Seg2::Line { a: Vec2::new(-4.240146331160732, 4.770876093763973), b: Vec2::new(-6.221769934215358, 1.4735845667301182) },
        Seg2::Arc { center: Vec2::new(-5.155251823711295, 0.8326229036401526), radius: 1.2443041161967636, start: 2.6004490129111795, sweep: 0.7485732890549924 },
        Seg2::Line { a: Vec2::new(-6.3728824129740635, 0.5763642810031462), b: Vec2::new(-5.614257989832427, -3.0282921940593335) },
        Seg2::Arc { center: Vec2::new(-4.39662740056966, -2.772033571422327), radius: 1.2443041161967636, start: -2.934163005213415, sweep: 0.8432442130863784 },
        Seg2::Line { a: Vec2::new(-5.015029638567675, -3.8517888240713964), b: Vec2::new(-0.8090308560348611, -6.260667182156651) },
        Seg2::Arc { center: Vec2::new(-0.19062861803684594, -5.180911929507582), radius: 1.2443041161967636, start: -2.0909187921270362, sweep: 0.8805582144962374 },
        Seg2::Line { a: Vec2::new(0.24821506627551437, -6.3452610843247115), b: Vec2::new(4.06723683064678, -4.905870181164739) },
        Seg2::Arc { center: Vec2::new(3.62839314633442, -3.7415210263476104), radius: 1.2443041161967636, start: -1.2103605776307993, sweep: 0.7863961557581488 },
        Seg2::Line { a: Vec2::new(4.7625330897062925, -4.253399256430365), b: Vec2::new(6.343127021834067, -0.7513657505562973) },
        Seg2::Arc { center: Vec2::new(5.208987078462194, -0.23948752047354327), radius: 1.2443041161967636, start: -0.42396442187265027, sweep: 0.7768531632895849 },
        Seg2::Line { a: Vec2::new(6.376614999574908, 0.19055639754205628), b: Vec2::new(4.9609598951774805, 4.034253185971496) },
    ];
    let body = extrude(&Plane::XY, &[Region2 { outer: Loop2 { segs }, holes: vec![] }], 0.0, 9.917415180149897).unwrap().pop().unwrap();
    report("suite", &body, Vec3::new(-2.8998279427729137, -5.06321656131789, 9.917415180149897), 1.551402468461977);
}

#[test]
fn probe_23557_plate_stand_in() {
    use std::f64::consts::FRAC_PI_2;
    let (w, d, c) = (60.0, 40.0, 3.0);
    let segs = vec![
        Seg2::Line { a: Vec2::new(c, 0.0), b: Vec2::new(w - c, 0.0) },
        Seg2::Arc { center: Vec2::new(w - c, c), radius: c, start: -FRAC_PI_2, sweep: FRAC_PI_2 },
        Seg2::Line { a: Vec2::new(w, c), b: Vec2::new(w, d - c) },
        Seg2::Arc { center: Vec2::new(w - c, d - c), radius: c, start: 0.0, sweep: FRAC_PI_2 },
        Seg2::Line { a: Vec2::new(w - c, d), b: Vec2::new(c, d) },
        Seg2::Arc { center: Vec2::new(c, d - c), radius: c, start: FRAC_PI_2, sweep: FRAC_PI_2 },
        Seg2::Line { a: Vec2::new(0.0, d - c), b: Vec2::new(0.0, c) },
        Seg2::Arc { center: Vec2::new(c, c), radius: c, start: 2.0 * FRAC_PI_2, sweep: FRAC_PI_2 },
    ];
    let body = extrude(&Plane::XY, &[Region2 { outer: Loop2 { segs }, holes: vec![] }], 0.0, 10.0).unwrap().pop().unwrap();
    for r in [2.0, 5.0] {
        report("plate", &body, Vec3::new(30.0, 0.0, 10.0), r);
    }
}
