use serde_json::{Value, json};

fn definition(mut fields: Value) -> Value {
    fields["schema_version"] = json!(1);
    fields
}

#[test]
fn legacy_v1_saved_definition_serialization_preserves_the_original_definition_bytes() {
    use neondojo::position_browser::PositionFilterDefinition;
    for sort in ["match", "loss"] {
        let parsed: PositionFilterDefinition =
            serde_json::from_value(definition(json!({"sort":sort}))).unwrap();
        let expected = format!(
            r#"{{"schema_version":1,"database_id":null,"q":null,"player":null,"match_name":null,"tournament":null,"round":null,"tag":null,"comment":null,"position_id":null,"match_points_min":null,"match_points_max":null,"die1":null,"die2":null,"white_score":null,"black_score":null,"crawford":null,"cube_value":null,"analysis_state":null,"min_loss":null,"max_loss":null,"sort":"{sort}"}}"#
        );
        assert_eq!(serde_json::to_string(&parsed).unwrap(), expected);
        let mut with_direction = definition(json!({"sort":sort,"direction":"asc"}));
        let directed: PositionFilterDefinition =
            serde_json::from_value(with_direction.clone()).expect("optional direction accepted");
        assert_eq!(serde_json::to_value(directed).unwrap()["direction"], "asc");
        with_direction["direction"] = json!("sideways");
        assert!(serde_json::from_value::<PositionFilterDefinition>(with_direction).is_err());
    }
}

#[test]
fn game_plan_filters_round_trip_without_changing_legacy_serialization() {
    use neondojo::position_browser::PositionFilterDefinition;
    let legacy: PositionFilterDefinition =
        serde_json::from_value(json!({"schema_version":1})).unwrap();
    assert!(
        serde_json::to_value(legacy)
            .unwrap()
            .get("game_plan")
            .is_none()
    );
    let filter: PositionFilterDefinition =
        serde_json::from_value(json!({"schema_version":1,"game_plan":"priming"})).unwrap();
    assert_eq!(
        serde_json::to_value(filter).unwrap()["game_plan"],
        "priming"
    );
    assert!(
        serde_json::from_value::<PositionFilterDefinition>(
            json!({"schema_version":1,"game_plan":"unknown"})
        )
        .is_err()
    );
}
