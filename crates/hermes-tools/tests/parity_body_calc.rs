//! Parity oracles for `optional-skills/health/fitness-nutrition/scripts/body_calc.py`
//! @ a6d60ed (210 LOC). No dedicated upstream test module exists; every
//! case below is derived from the upstream formulas and print statements
//! verbatim.

use hermes_tools::body_calc::{
    activity_level, bmi_category, bmi_value, bmr_mifflin, body_fat_category, body_fat_percent,
    classify_macro_goal, dispatch, macro_grams, macro_targets, one_rm_estimates, py_float,
    render_bmi, render_bodyfat, render_macros, render_one_rm, render_tdee, usage_text,
    MacroGoal, TRAINING_TABLE,
};

#[test]
fn bmi_renders_exact_output() {
    assert_eq!(
        render_bmi(70.0, 175.0),
        "BMI: 22.9 — Normal weight\n\nRanges:\n  Underweight : < 18.5\n  Normal      : 18.5 – 24.9\n  Overweight  : 25.0 – 29.9\n  Obese       : 30.0+\n"
    );
}

#[test]
fn bmi_categories_hit_thresholds() {
    assert!((bmi_value(70.0, 175.0) - 22.857).abs() < 0.01);
    assert_eq!(bmi_category(18.4), "Underweight");
    assert_eq!(bmi_category(18.5), "Normal weight");
    assert_eq!(bmi_category(24.9), "Normal weight");
    assert_eq!(bmi_category(25.0), "Overweight");
    assert_eq!(bmi_category(29.9), "Overweight");
    assert_eq!(bmi_category(30.0), "Obese");
    assert_eq!(render_bmi(50.0, 180.0).lines().next().unwrap(), "BMI: 15.4 — Underweight");
    assert!(render_bmi(95.0, 175.0).starts_with("BMI: 31.0 — Obese"));
}

#[test]
fn tdee_renders_exact_output() {
    assert_eq!(
        render_tdee(70.0, 175.0, 30, "M", 3),
        "BMR (Mifflin-St Jeor): 1649 kcal/day\nActivity: Moderately active (3-5 days/week) (x1.55)\nTDEE: 2556 kcal/day\n\nCalorie targets:\n  Aggressive cut (-750): 1806 kcal/day\n  Fat loss       (-500): 2056 kcal/day\n  Mild cut       (-250): 2306 kcal/day\n  Maintenance          : 2556 kcal/day\n  Lean bulk      (+250): 2806 kcal/day\n  Bulk           (+500): 3056 kcal/day\n"
    );
}

#[test]
fn tdee_female_branch_and_activity_table() {
    assert!((bmr_mifflin(60.0, 165.0, 30, "F") - 1320.25).abs() < 0.01);
    // Any non-M sex takes the female branch, like upstream.
    assert_eq!(
        bmr_mifflin(60.0, 165.0, 30, "f"),
        bmr_mifflin(60.0, 165.0, 30, "F")
    );
    assert_eq!(activity_level(1), ("Sedentary (desk job, no exercise)", 1.2));
    assert_eq!(activity_level(2), ("Lightly active (1-3 days/week)", 1.375));
    assert_eq!(activity_level(4), ("Very active (6-7 days/week)", 1.725));
    assert_eq!(activity_level(5), ("Extremely active (athlete + physical job)", 1.9));
    assert_eq!(activity_level(9), ("Moderate", 1.55));
    let female = render_tdee(60.0, 165.0, 30, "F", 1);
    assert!(female.starts_with("BMR (Mifflin-St Jeor): 1320 kcal/day\n"));
    assert!(female.contains("Activity: Sedentary (desk job, no exercise) (x1.2)\n"));
    assert!(female.contains("TDEE: 1584 kcal/day\n"));
}

#[test]
fn one_rm_single_and_validation() {
    assert_eq!(render_one_rm(100.0, 1), Ok("1RM = 100.0 (actual single)\n".to_string()));
    assert_eq!(
        render_one_rm(100.0, 0),
        Err("Error: reps must be at least 1.".to_string())
    );
    assert_eq!(
        render_one_rm(100.0, -3),
        Err("Error: reps must be at least 1.".to_string())
    );
}

#[test]
fn one_rm_estimates_match_upstream_formulas() {
    let (epley, brzycki, lombardi, avg) = one_rm_estimates(100.0, 5);
    assert!((epley - 116.6667).abs() < 0.01);
    assert!((brzycki - 112.5).abs() < 0.01);
    assert!((lombardi - 117.4618).abs() < 0.01);
    assert!((avg - 115.5428).abs() < 0.01);
    // Brzycki zero branch at reps >= 37.
    let (_, brzycki_old, _, _) = one_rm_estimates(100.0, 37);
    assert_eq!(brzycki_old, 0.0);
    assert_eq!(TRAINING_TABLE.len(), 9);
    assert_eq!(TRAINING_TABLE[0], (100, "1"));
}

#[test]
fn one_rm_render_pins_header_and_rows() {
    let out = render_one_rm(100.0, 5).unwrap();
    assert!(out.starts_with("Estimated 1RM (100.0 x 5 reps):\n"));
    assert!(out.contains("  Epley    : 116.7\n"));
    assert!(out.contains("  Brzycki  : 112.5\n"));
    assert!(out.contains("  Lombardi : 117.5\n"));
    assert!(out.contains("  Average  : 115.5\n"));
    assert!(out.contains("Training percentages off average 1RM:\n"));
    assert!(out.contains("  100% =   115.5  (~1 reps)\n"));
    assert!(out.contains("   60% =    69.3  (~15-20 reps)\n"));
    // Integral weights keep the Python `.0` spelling in the header.
    assert!(render_one_rm(82.5, 5).unwrap().starts_with("Estimated 1RM (82.5 x 5 reps):\n"));
    assert_eq!(py_float(100.0), "100.0");
    assert_eq!(py_float(82.5), "82.5");
}

#[test]
fn macros_cut_renders_exact_output() {
    assert_eq!(classify_macro_goal("cut"), MacroGoal::Cut);
    assert_eq!(classify_macro_goal("LOSE"), MacroGoal::Cut);
    assert_eq!(classify_macro_goal("deficit"), MacroGoal::Cut);
    assert_eq!(classify_macro_goal("BULK"), MacroGoal::Bulk);
    assert_eq!(classify_macro_goal("gain"), MacroGoal::Bulk);
    assert_eq!(classify_macro_goal("surplus"), MacroGoal::Bulk);
    assert_eq!(classify_macro_goal("maintain"), MacroGoal::Maintain);
    assert_eq!(classify_macro_goal("anything-else"), MacroGoal::Maintain);
    let (cals, p, f, c, label) = macro_targets(2500.0, "cut");
    assert_eq!((cals, p, f, c, label), (2000.0, 0.40, 0.30, 0.30, "Fat Loss (-500 kcal)"));
    let (grams_p, grams_f, grams_c) = macro_grams(cals, p, f, c);
    assert!((grams_p - 200.0).abs() < 0.01);
    assert!((grams_f - 66.6667).abs() < 0.01);
    assert!((grams_c - 150.0).abs() < 0.01);
    assert_eq!(
        render_macros(2500.0, "cut"),
        "Goal: Fat Loss (-500 kcal)\nDaily calories: 2000 kcal\n\n  Protein :    200g (40%)  = 800 kcal\n  Fat     :     67g (30%)  = 600 kcal\n  Carbs   :    150g (30%)  = 600 kcal\n\nPer meal (3 meals): P 67g | F 22g | C 50g\nPer meal (4 meals): P 50g | F 17g | C 38g\n"
    );
}

#[test]
fn macros_bulk_and_maintain_labels() {
    let bulk = render_macros(2500.0, "bulk");
    assert!(bulk.starts_with("Goal: Lean Bulk (+400 kcal)\nDaily calories: 2900 kcal\n"));
    assert!(bulk.contains("  Protein :"));
    let maintain = render_macros(2000.0, "maintain");
    assert!(maintain.starts_with("Goal: Maintenance\nDaily calories: 2000 kcal\n"));
    assert!(maintain.contains("  Carbs   :    200g (40%)  = 800 kcal\n"));
}

#[test]
fn bodyfat_percent_and_render() {
    let bf = body_fat_percent("M", 40.0, 85.0, 0.0, 180.0).unwrap();
    assert!((bf - 20.99).abs() < 0.15, "male bf={bf}");
    let out = render_bodyfat("M", 40.0, 85.0, 0.0, 180.0).unwrap();
    assert!(out.starts_with("Estimated body fat: 21.0%\n"));
    assert!(out.contains("Category: Average (18-24%)\n"));
    assert!(out.ends_with("Method: US Navy circumference formula\n"));
    // Female branch uses waist + hip.
    let bf_f = body_fat_percent("F", 30.0, 70.0, 90.0, 160.0).unwrap();
    assert!((bf_f - 51.3).abs() < 0.5, "female bf={bf_f}");
    let out_f = render_bodyfat("f", 30.0, 70.0, 90.0, 160.0).unwrap();
    assert!(out_f.contains("Category: Obese (32%+)\n"));
    // Domain errors carry the exact upstream message.
    assert_eq!(
        body_fat_percent("M", 40.0, 40.0, 0.0, 180.0),
        Err("Error: waist must be larger than neck.".to_string())
    );
    assert_eq!(
        body_fat_percent("F", 40.0, 30.0, 10.0, 160.0),
        Err("Error: waist + hip must be larger than neck.".to_string())
    );
}

#[test]
fn bodyfat_category_thresholds() {
    for (bf, want) in [
        (5.9, "Essential fat (2-5%)"),
        (6.0, "Athletic (6-13%)"),
        (13.9, "Athletic (6-13%)"),
        (14.0, "Fitness (14-17%)"),
        (17.9, "Fitness (14-17%)"),
        (18.0, "Average (18-24%)"),
        (24.9, "Average (18-24%)"),
        (25.0, "Obese (25%+)"),
    ] {
        assert_eq!(body_fat_category(bf, true), want, "male {bf}");
    }
    for (bf, want) in [
        (13.9, "Essential fat (10-13%)"),
        (14.0, "Athletic (14-20%)"),
        (20.9, "Athletic (14-20%)"),
        (21.0, "Fitness (21-24%)"),
        (24.9, "Fitness (21-24%)"),
        (25.0, "Average (25-31%)"),
        (31.9, "Average (25-31%)"),
        (32.0, "Obese (32%+)"),
    ] {
        assert_eq!(body_fat_category(bf, false), want, "female {bf}");
    }
}

#[test]
fn dispatch_mirrors_main_routing() {
    assert_eq!(dispatch(&["bmi", "70", "175"]), Ok(render_bmi(70.0, 175.0)));
    assert_eq!(
        dispatch(&["tdee", "70", "175", "30", "M", "3"]),
        Ok(render_tdee(70.0, 175.0, 30, "M", 3))
    );
    assert_eq!(dispatch(&["1rm", "100", "1"]), Ok("1RM = 100.0 (actual single)\n".to_string()));
    assert_eq!(dispatch(&["orm", "100", "1"]), dispatch(&["1rm", "100", "1"]));
    assert_eq!(dispatch(&["BMI", "70", "175"]), dispatch(&["bmi", "70", "175"]));
    assert_eq!(dispatch(&["macros", "2500", "cut"]), Ok(render_macros(2500.0, "cut")));
    assert_eq!(
        dispatch(&["bodyfat", "M", "40", "85", "180"]),
        render_bodyfat("M", 40.0, 85.0, 0.0, 180.0)
    );
    assert_eq!(
        dispatch(&["bodyfat", "F", "30", "70", "90", "160"]),
        render_bodyfat("F", 30.0, 70.0, 90.0, 160.0)
    );
    // Domain errors surface without usage text, like upstream's direct exit.
    assert_eq!(dispatch(&["1rm", "100", "0"]), Err("Error: reps must be at least 1.".to_string()));
    // Unknown commands and bad input fold usage in, like upstream's except path.
    let unknown = dispatch(&["nope"]).unwrap_err();
    assert!(unknown.starts_with("Unknown command: nope\n"));
    assert!(unknown.contains("Subcommands:"));
    let short = dispatch(&["bmi", "70"]).unwrap_err();
    assert!(short.starts_with("Error: missing arguments\n"));
    assert!(short.contains("Subcommands:"));
    let bad = dispatch(&["bmi", "x", "175"]).unwrap_err();
    assert!(bad.starts_with("Error: "));
    assert!(bad.contains("Subcommands:"));
    let empty = dispatch(&[]).unwrap_err();
    assert!(empty.contains("Subcommands:"));
}

#[test]
fn usage_text_matches_upstream_docstring() {
    let usage = usage_text();
    assert!(usage.contains("body_calc.py — All-in-one fitness calculator."));
    assert!(usage.contains("bmi      <weight_kg> <height_cm>"));
    assert!(usage.contains("tdee     <weight_kg> <height_cm> <age> <M|F> <activity 1-5>"));
    assert!(usage.contains("1rm      <weight> <reps>"));
    assert!(usage.contains("macros   <tdee_kcal> <cut|maintain|bulk>"));
    assert!(usage.contains("bodyfat  <M|F> <neck_cm> <waist_cm> [hip_cm] <height_cm>"));
}
