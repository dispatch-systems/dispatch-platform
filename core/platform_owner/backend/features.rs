//! Feature diagnostics for the platform owner's DSP page.
use crate::{
    Result,
    db::{FromRow, Row, Store},
    platform_owner::api::types::{DspFeatureReport, FeatureState, Visibility},
    tenancy::{
        catalog::{Kind, catalog},
        visibility::visibility,
    },
};

impl FromRow for FeatureState {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            feature: row.get("feature")?,
            enabled: row.get("enabled")?,
            visibility: visibility(row.get("shown")?, row.get("beta")?),
        })
    }
}
impl Store {
    /// Every feature of the catalog as the DSP has it, for the platform's DSP page.
    pub fn feature_report(&self, dsp: &str) -> Result<DspFeatureReport> {
        let row = self.find_dsp(dsp)?;
        let stored: Vec<FeatureState> = self.platform.query_as(
            "SELECT feature,enabled,shown,beta FROM dsp_features WHERE dsp_id=?",
            [dsp],
        )?;
        let features = catalog()
            .iter()
            .filter(|feature| feature.owner.is_none() || feature.owner == row.custom_id.as_deref())
            .map(|f| {
                stored
                    .iter()
                    .find(|s| s.feature == f.id)
                    .cloned()
                    .map(|state| FeatureState {
                        enabled: state.enabled || f.mandatory,
                        visibility: if f.mandatory || f.kind == Kind::Connection {
                            Visibility::Shown
                        } else {
                            state.visibility
                        },
                        ..state
                    })
                    .unwrap_or(FeatureState {
                        feature: f.id.to_owned(),
                        enabled: f.default,
                        visibility: Visibility::Shown,
                    })
            })
            .collect();
        let custom = crate::tenancy::custom::catalog(row.custom_id.as_deref());
        Ok(DspFeatureReport {
            features,
            custom: (!custom.is_empty()).then_some(custom),
        })
    }
}
