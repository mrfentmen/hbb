//! All-in-one fitness calculator: BMI, TDEE, one-rep max, macros, body fat.
//!
//! PARITY: optional-skills/health/fitness-nutrition/scripts/body_calc.py
//! @ a6d60ed (210 LOC, ported 1:1).
//!
//! Divergence: upstream prints to stdout and calls `sys.exit(1)` on
//! errors; here every subcommand returns its rendered text (trailing
//! newline included) and failures return `Err` carrying the exact
//! upstream message — except number-parse failures, which carry the
//! Rust parse message after the same `Error: ` prefix. Arity/parse/unknown-command errors fold the usage
//! text in, matching upstream's `except`/`usage()` path; domain errors
//! (`reps < 1`, bad waist/neck) carry only the `Error: ...` line, like
//! upstream's direct `sys.exit(1)`.

/// Usage text mirroring the upstream module docstring.
pub const USAGE: &str = "\nbody_calc.py — All-in-one fitness calculator.\n\nSubcommands:\n  bmi      <weight_kg> <height_cm>\n  tdee     <weight_kg> <height_cm> <age> <M|F> <activity 1-5>\n  1rm      <weight> <reps>\n  macros   <tdee_kcal> <cut|maintain|bulk>\n  bodyfat  <M|F> <neck_cm> <waist_cm> [hip_cm] <height_cm>\n\nNo external dependencies — stdlib only.\n";

/// Usage text with the trailing newline `print()` adds.
pub fn usage_text() -> String {
    format!("{}\n", USAGE)
}

/// BMI value: `weight_kg / (height_m^2)`.
pub fn bmi_value(weight_kg: f64, height_cm: f64) -> f64 {
    let h = height_cm / 100.0;
    weight_kg / (h * h)
}

/// BMI category for a BMI value (thresholds verbatim from upstream).
pub fn bmi_category(val: f64) -> &'static str {
    if val < 18.5 {
        "Underweight"
    } else if val < 25.0 {
        "Normal weight"
    } else if val < 30.0 {
        "Overweight"
    } else {
        "Obese"
    }
}

/// Rendered `bmi` output, byte-for-byte the upstream prints.
pub fn render_bmi(weight_kg: f64, height_cm: f64) -> String {
    let val = bmi_value(weight_kg, height_cm);
    let cat = bmi_category(val);
    let mut out = String::new();
    out.push_str(&format!("BMI: {:.1} — {}\n", val, cat));
    out.push('\n');
    out.push_str("Ranges:\n");
    out.push_str("  Underweight : < 18.5\n");
    out.push_str("  Normal      : 18.5 – 24.9\n");
    out.push_str("  Overweight  : 25.0 – 29.9\n");
    out.push_str("  Obese       : 30.0+\n");
    out
}

/// Mifflin-St Jeor BMR. Any `sex` other than M (case-insensitive) takes
/// the female branch, exactly like upstream's `if sex.upper() == "M"`.
pub fn bmr_mifflin(weight_kg: f64, height_cm: f64, age: i64, sex: &str) -> f64 {
    if sex.eq_ignore_ascii_case("m") {
        10.0 * weight_kg + 6.25 * height_cm - 5.0 * age as f64 + 5.0
    } else {
        10.0 * weight_kg + 6.25 * height_cm - 5.0 * age as f64 - 161.0
    }
}

/// Activity label + multiplier. Unknown levels fall back to
/// `("Moderate", 1.55)`, like upstream's `dict.get(activity, ...)`.
pub fn activity_level(level: i64) -> (&'static str, f64) {
    match level {
        1 => ("Sedentary (desk job, no exercise)", 1.2),
        2 => ("Lightly active (1-3 days/week)", 1.375),
        3 => ("Moderately active (3-5 days/week)", 1.55),
        4 => ("Very active (6-7 days/week)", 1.725),
        5 => ("Extremely active (athlete + physical job)", 1.9),
        _ => ("Moderate", 1.55),
    }
}

/// TDEE value: BMR × activity multiplier.
pub fn tdee_value(weight_kg: f64, height_cm: f64, age: i64, sex: &str, activity: i64) -> f64 {
    bmr_mifflin(weight_kg, height_cm, age, sex) * activity_level(activity).1
}

/// Rendered `tdee` output, byte-for-byte the upstream prints.
pub fn render_tdee(weight_kg: f64, height_cm: f64, age: i64, sex: &str, activity: i64) -> String {
    let bmr = bmr_mifflin(weight_kg, height_cm, age, sex);
    let (label, mult) = activity_level(activity);
    let total = bmr * mult;
    let mut out = String::new();
    out.push_str(&format!("BMR (Mifflin-St Jeor): {:.0} kcal/day\n", bmr));
    out.push_str(&format!("Activity: {} (x{})\n", label, mult));
    out.push_str(&format!("TDEE: {:.0} kcal/day\n", total));
    out.push('\n');
    out.push_str("Calorie targets:\n");
    out.push_str(&format!("  Aggressive cut (-750): {:.0} kcal/day\n", total - 750.0));
    out.push_str(&format!("  Fat loss       (-500): {:.0} kcal/day\n", total - 500.0));
    out.push_str(&format!("  Mild cut       (-250): {:.0} kcal/day\n", total - 250.0));
    out.push_str(&format!("  Maintenance          : {:.0} kcal/day\n", total));
    out.push_str(&format!("  Lean bulk      (+250): {:.0} kcal/day\n", total + 250.0));
    out.push_str(&format!("  Bulk           (+500): {:.0} kcal/day\n", total + 500.0));
    out
}

/// Python `str(float)` spelling for the `Estimated 1RM (W x R reps):`
/// header: integral floats render as `100.0`, not `100`.
pub fn py_float(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 {
        format!("{:.1}", n)
    } else {
        n.to_string()
    }
}

/// Epley / Brzycki / Lombardi estimates + their mean.
/// `reps < 37` guards the Brzycki zero branch, verbatim from upstream.
pub fn one_rm_estimates(weight: f64, reps: i64) -> (f64, f64, f64, f64) {
    let reps_f = reps as f64;
    let epley = weight * (1.0 + reps_f / 30.0);
    let brzycki = if reps < 37 {
        weight * (36.0 / (37.0 - reps_f))
    } else {
        0.0
    };
    let lombardi = weight * reps_f.powf(0.1);
    let avg = (epley + brzycki + lombardi) / 3.0;
    (epley, brzycki, lombardi, avg)
}

/// Training-percentage table rows: (percent, rep-range label).
pub const TRAINING_TABLE: &[(i64, &str)] = &[
    (100, "1"),
    (95, "1-2"),
    (90, "3-4"),
    (85, "4-6"),
    (80, "6-8"),
    (75, "8-10"),
    (70, "10-12"),
    (65, "12-15"),
    (60, "15-20"),
];

/// Rendered `1rm` output. `Err` carries the exact upstream message for
/// `reps < 1` (no usage text, like upstream's direct exit).
pub fn render_one_rm(weight: f64, reps: i64) -> Result<String, String> {
    if reps < 1 {
        return Err("Error: reps must be at least 1.".to_string());
    }
    if reps == 1 {
        return Ok(format!("1RM = {:.1} (actual single)\n", weight));
    }
    let (epley, brzycki, lombardi, avg) = one_rm_estimates(weight, reps);
    let mut out = String::new();
    out.push_str(&format!(
        "Estimated 1RM ({} x {} reps):\n",
        py_float(weight),
        reps
    ));
    out.push_str(&format!("  Epley    : {:.1}\n", epley));
    out.push_str(&format!("  Brzycki  : {:.1}\n", brzycki));
    out.push_str(&format!("  Lombardi : {:.1}\n", lombardi));
    out.push_str(&format!("  Average  : {:.1}\n", avg));
    out.push('\n');
    out.push_str("Training percentages off average 1RM:\n");
    for (pct, rep_range) in TRAINING_TABLE {
        out.push_str(&format!(
            "  {:>3}% = {:>7.1}  (~{} reps)\n",
            pct,
            avg * *pct as f64 / 100.0,
            rep_range
        ));
    }
    Ok(out)
}

/// Macro goal class, from the upstream alias sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroGoal {
    Cut,
    Bulk,
    Maintain,
}

/// Classify the `macros` goal string (case-insensitive, upstream aliases).
pub fn classify_macro_goal(goal: &str) -> MacroGoal {
    match goal.to_ascii_lowercase().as_str() {
        "cut" | "lose" | "deficit" => MacroGoal::Cut,
        "bulk" | "gain" | "surplus" => MacroGoal::Bulk,
        _ => MacroGoal::Maintain,
    }
}

/// (target calories, protein share, fat share, carb share, goal label).
pub fn macro_targets(tdee_kcal: f64, goal: &str) -> (f64, f64, f64, f64, &'static str) {
    match classify_macro_goal(goal) {
        MacroGoal::Cut => (tdee_kcal - 500.0, 0.40, 0.30, 0.30, "Fat Loss (-500 kcal)"),
        MacroGoal::Bulk => (tdee_kcal + 400.0, 0.30, 0.25, 0.45, "Lean Bulk (+400 kcal)"),
        MacroGoal::Maintain => (tdee_kcal, 0.30, 0.30, 0.40, "Maintenance"),
    }
}

/// (protein g, fat g, carb g) for a calorie target and shares.
pub fn macro_grams(cals: f64, p: f64, f: f64, c: f64) -> (f64, f64, f64) {
    (cals * p / 4.0, cals * f / 9.0, cals * c / 4.0)
}

/// Rendered `macros` output, byte-for-byte the upstream prints.
pub fn render_macros(tdee_kcal: f64, goal: &str) -> String {
    let (cals, p, f, c, label) = macro_targets(tdee_kcal, goal);
    let (prot_g, fat_g, carb_g) = macro_grams(cals, p, f, c);
    let mut out = String::new();
    out.push_str(&format!("Goal: {}\n", label));
    out.push_str(&format!("Daily calories: {:.0} kcal\n", cals));
    out.push('\n');
    out.push_str(&format!(
        "  Protein : {:>6.0}g ({:.0}%)  = {:.0} kcal\n",
        prot_g,
        p * 100.0,
        prot_g * 4.0
    ));
    out.push_str(&format!(
        "  Fat     : {:>6.0}g ({:.0}%)  = {:.0} kcal\n",
        fat_g,
        f * 100.0,
        fat_g * 9.0
    ));
    out.push_str(&format!(
        "  Carbs   : {:>6.0}g ({:.0}%)  = {:.0} kcal\n",
        carb_g,
        c * 100.0,
        carb_g * 4.0
    ));
    out.push('\n');
    out.push_str(&format!(
        "Per meal (3 meals): P {:.0}g | F {:.0}g | C {:.0}g\n",
        prot_g / 3.0,
        fat_g / 3.0,
        carb_g / 3.0
    ));
    out.push_str(&format!(
        "Per meal (4 meals): P {:.0}g | F {:.0}g | C {:.0}g\n",
        prot_g / 4.0,
        fat_g / 4.0,
        carb_g / 4.0
    ));
    out
}

/// US Navy body-fat percent. `hip_cm` is ignored for M, exactly like
/// upstream (which passes 0). `Err` carries the exact upstream message.
pub fn body_fat_percent(
    sex: &str,
    neck_cm: f64,
    waist_cm: f64,
    hip_cm: f64,
    height_cm: f64,
) -> Result<f64, String> {
    if sex.eq_ignore_ascii_case("m") {
        if waist_cm <= neck_cm {
            return Err("Error: waist must be larger than neck.".to_string());
        }
        let bf = 86.010 * (waist_cm - neck_cm).log10() - 70.041 * height_cm.log10() + 36.76;
        Ok(bf)
    } else {
        if (waist_cm + hip_cm) <= neck_cm {
            return Err("Error: waist + hip must be larger than neck.".to_string());
        }
        let bf = 163.205 * (waist_cm + hip_cm - neck_cm).log10()
            - 97.684 * height_cm.log10()
            - 78.387;
        Ok(bf)
    }
}

/// Body-fat category for a percent; `male` selects the M table.
pub fn body_fat_category(bf: f64, male: bool) -> &'static str {
    if male {
        for (threshold, label) in [
            (6.0, "Essential fat (2-5%)"),
            (14.0, "Athletic (6-13%)"),
            (18.0, "Fitness (14-17%)"),
            (25.0, "Average (18-24%)"),
        ] {
            if bf < threshold {
                return label;
            }
        }
        "Obese (25%+)"
    } else {
        for (threshold, label) in [
            (14.0, "Essential fat (10-13%)"),
            (21.0, "Athletic (14-20%)"),
            (25.0, "Fitness (21-24%)"),
            (32.0, "Average (25-31%)"),
        ] {
            if bf < threshold {
                return label;
            }
        }
        "Obese (32%+)"
    }
}

/// Rendered `bodyfat` output. `Err` carries the exact upstream message.
pub fn render_bodyfat(
    sex: &str,
    neck_cm: f64,
    waist_cm: f64,
    hip_cm: f64,
    height_cm: f64,
) -> Result<String, String> {
    let bf = body_fat_percent(sex, neck_cm, waist_cm, hip_cm, height_cm)?;
    let male = sex.eq_ignore_ascii_case("m");
    let cat = body_fat_category(bf, male);
    let mut out = String::new();
    out.push_str(&format!("Estimated body fat: {:.1}%\n", bf));
    out.push_str(&format!("Category: {}\n", cat));
    out.push_str("Method: US Navy circumference formula\n");
    Ok(out)
}

fn parse_f64(s: &str) -> Result<f64, String> {
    s.parse::<f64>()
        .map_err(|e| format!("Error: {}\n{}", e, usage_text()))
}

fn parse_i64(s: &str) -> Result<i64, String> {
    s.parse::<i64>()
        .map_err(|e| format!("Error: {}\n{}", e, usage_text()))
}

fn arity_error() -> String {
    format!("Error: missing arguments\n{}", usage_text())
}

/// Argv dispatch mirroring upstream `main()`.
///
/// `args[0]` is the subcommand (`bmi`, `tdee`, `1rm`/`orm`, `macros`,
/// `bodyfat`), case-insensitive. `Ok` holds the rendered text;
/// parse/arity/unknown-command failures hold the upstream `Error: ...`
/// line plus usage text. Domain failures hold only the `Error: ...`
/// line, like upstream's direct exits.
pub fn dispatch(args: &[&str]) -> Result<String, String> {
    let cmd = args.first().ok_or_else(usage_text)?;
    match cmd.to_ascii_lowercase().as_str() {
        "bmi" => {
            if args.len() < 3 {
                return Err(arity_error());
            }
            let w = parse_f64(args[1])?;
            let h = parse_f64(args[2])?;
            Ok(render_bmi(w, h))
        }
        "tdee" => {
            if args.len() < 6 {
                return Err(arity_error());
            }
            let w = parse_f64(args[1])?;
            let h = parse_f64(args[2])?;
            let age = parse_i64(args[3])?;
            let activity = parse_i64(args[5])?;
            Ok(render_tdee(w, h, age, args[4], activity))
        }
        "1rm" | "orm" => {
            if args.len() < 3 {
                return Err(arity_error());
            }
            let w = parse_f64(args[1])?;
            let reps = parse_i64(args[2])?;
            render_one_rm(w, reps)
        }
        "macros" => {
            if args.len() < 3 {
                return Err(arity_error());
            }
            let tdee = parse_f64(args[1])?;
            Ok(render_macros(tdee, args[2]))
        }
        "bodyfat" => {
            if args.len() < 2 {
                return Err(arity_error());
            }
            let sex = args[1];
            if sex.eq_ignore_ascii_case("m") {
                if args.len() < 5 {
                    return Err(arity_error());
                }
                let neck = parse_f64(args[2])?;
                let waist = parse_f64(args[3])?;
                let height = parse_f64(args[4])?;
                render_bodyfat(sex, neck, waist, 0.0, height)
            } else {
                if args.len() < 6 {
                    return Err(arity_error());
                }
                let neck = parse_f64(args[2])?;
                let waist = parse_f64(args[3])?;
                let hip = parse_f64(args[4])?;
                let height = parse_f64(args[5])?;
                render_bodyfat(sex, neck, waist, hip, height)
            }
        }
        _ => Err(format!("Unknown command: {}\n{}", cmd, usage_text())),
    }
}
