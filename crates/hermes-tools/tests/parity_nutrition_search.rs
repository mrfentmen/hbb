//! Parity oracles for
//! `optional-skills/health/fitness-nutrition/scripts/nutrition_search.py` @ a6d60ed.
//! Upstream ships no dedicated test; the contract below is the script's own
//! observable behavior: URL shape, query routing, nutrient rendering, and
//! the DEMO_KEY tip.

use hermes_tools::nutrition_search::{
    self, Food, FoodNutrient, NutritionSearchError, SearchExecutor, SearchRequest,
};

fn food_fixture() -> Food {
    let named = |name: &str, value: serde_json::Value| FoodNutrient {
        nutrient_name: name.to_string(),
        value: Some(value),
    };
    Food {
        description: Some("Chicken, breast, roasted".to_string()),
        fdc_id: Some(serde_json::json!(171077)),
        nutrients: vec![
            named("Energy", serde_json::json!(165)),
            named("Protein", serde_json::json!(31.02)),
            named("Total lipid (fat)", serde_json::json!(3.57)),
            named("Carbohydrate, by difference", serde_json::json!(0)),
            named("Fiber, total dietary", serde_json::json!(0)),
            named("Sugars, total including NLEA", serde_json::json!(0)),
        ],
    }
}

#[test]
fn search_url_matches_upstream_shape() {
    let url = nutrition_search::build_search_url(
        nutrition_search::API_BASE,
        nutrition_search::DEMO_KEY,
        "chicken breast",
        2,
    )
    .expect("url builds");
    assert_eq!(
        url,
        "https://api.nal.usda.gov/fdc/v1/foods/search?api_key=DEMO_KEY&query=chicken%20breast&pageSize=2&dataType=Foundation,SR%20Legacy"
    );
}

#[test]
fn quote_keeps_slash_and_encodes_space() {
    assert_eq!(nutrition_search::quote_query("a/b c"), "a/b%20c");
    assert_eq!(nutrition_search::quote_query("rice"), "rice");
}

#[test]
fn request_carries_accept_header_and_timeout() {
    let req = nutrition_search::build_search_request("oats", 2, "KEY123").expect("request builds");
    assert!(req.url.contains("query=oats"));
    assert_eq!(req.accept, "application/json");
    assert_eq!(req.timeout_secs, 15);
}

#[test]
fn empty_query_and_zero_page_size_are_typed_errors() {
    assert_eq!(
        nutrition_search::build_search_url(nutrition_search::API_BASE, "K", "  ", 2),
        Err(NutritionSearchError::EmptyQuery)
    );
    assert_eq!(
        nutrition_search::build_search_url(nutrition_search::API_BASE, "K", "rice", 0),
        Err(NutritionSearchError::InvalidMaxResults(0))
    );
}

#[test]
fn api_key_resolution_prefers_env_and_detects_demo() {
    assert_eq!(nutrition_search::resolve_api_key(None), "DEMO_KEY");
    assert_eq!(nutrition_search::resolve_api_key(Some("")), "DEMO_KEY");
    assert_eq!(nutrition_search::resolve_api_key(Some("ABC")), "ABC");
    assert!(nutrition_search::is_demo_key("DEMO_KEY"));
    assert!(!nutrition_search::is_demo_key("ABC"));
}

#[test]
fn parse_and_format_round_trip_matches_display() {
    let body = r#"{"foods": [{
        "description": "Chicken, breast, roasted",
        "fdcId": 171077,
        "foodNutrients": [
            {"nutrientName": "Energy", "value": 165},
            {"nutrientName": "Protein", "value": 31.02},
            {"nutrientName": "Total lipid (fat)", "value": 3.57},
            {"nutrientName": "Carbohydrate, by difference", "value": 0},
            {"nutrientName": "Fiber, total dietary", "value": 0},
            {"nutrientName": "Sugars, total including NLEA", "value": 0}
        ]}]}"#;
    let parsed = nutrition_search::parse_search_response(body).expect("parses");
    assert_eq!(parsed.foods.len(), 1);
    assert_eq!(
        nutrition_search::format_food(&parsed.foods[0]),
        nutrition_search::format_food(&food_fixture())
    );
    let text = nutrition_search::format_food(&food_fixture());
    assert!(text.contains("  Chicken, breast, roasted"));
    assert!(text.contains("    Calories : 165 kcal"));
    assert!(text.contains("    Protein  : 31.02g"));
    assert!(text.contains("    Carbs    : 0g (fiber: 0g, sugar: 0g)"));
    assert!(text.contains("    FDC ID   : 171077"));
}

#[test]
fn missing_nutrients_render_as_question_marks() {
    let food = Food {
        description: None,
        fdc_id: None,
        nutrients: vec![],
    };
    let text = nutrition_search::format_food(&food);
    assert!(text.contains("  N/A"));
    assert!(text.contains("Calories : ? kcal"));
    assert!(text.contains("FDC ID   : N/A"));
}

#[test]
fn missing_foods_key_means_no_results() {
    let parsed = nutrition_search::parse_search_response(r#"{"totalHits": 0}"#).expect("parses");
    assert!(parsed.foods.is_empty());
}

#[test]
fn malformed_body_is_a_typed_parse_error() {
    assert!(matches!(
        nutrition_search::parse_search_response("not json"),
        Err(NutritionSearchError::ParseError(_))
    ));
}

#[test]
fn header_uppercases_query() {
    assert_eq!(
        nutrition_search::format_header("chicken breast"),
        "\n--- CHICKEN BREAST (per 100g) ---"
    );
}

#[test]
fn collect_queries_covers_argv_and_stdin_modes() {
    let argv = vec!["prog".to_string(), "rice".to_string(), "eggs".to_string()];
    assert_eq!(
        nutrition_search::collect_queries(&argv, &[]).expect("argv"),
        vec!["rice".to_string(), "eggs".to_string()]
    );
    let dash = vec!["prog".to_string(), "-".to_string()];
    let stdin = vec!["oats".to_string(), "  ".to_string(), " banana ".to_string()];
    assert_eq!(
        nutrition_search::collect_queries(&dash, &stdin).expect("stdin"),
        vec!["oats".to_string(), "banana".to_string()]
    );
    assert_eq!(
        nutrition_search::collect_queries(&["prog".to_string()], &[]),
        Err(NutritionSearchError::MissingQueries)
    );
}

#[test]
fn demo_tip_only_for_demo_key() {
    assert!(nutrition_search::demo_tip("DEMO_KEY")
        .expect("tip")
        .contains("USDA_API_KEY"));
    assert_eq!(nutrition_search::demo_tip("REAL"), None);
}

struct FixtureExecutor(&'static str);

impl SearchExecutor for FixtureExecutor {
    fn fetch_json(&self, request: &SearchRequest) -> Result<String, NutritionSearchError> {
        assert!(request.url.contains("query=oats"));
        Ok(self.0.to_string())
    }
}

#[test]
fn executor_seam_feeds_parser_without_network() {
    let req = nutrition_search::build_search_request("oats", 2, "DEMO_KEY").expect("request");
    let exec = FixtureExecutor(r#"{"foods": []}"#);
    let body = exec.fetch_json(&req).expect("fixture");
    assert!(nutrition_search::parse_search_response(&body).expect("parses").foods.is_empty());
}
