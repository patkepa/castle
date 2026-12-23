const COMPARISON_LIMIT: usize = 10;

pub(in crate::ui) struct SearchComparison {
    desktop_failed: bool,
    fallback_failed: bool,
    same_first: bool,
    exact_order: bool,
    overlap: usize,
    displacement: usize,
}

impl SearchComparison {
    pub(super) fn measure(desktop: Option<&[&str]>, fallback: Option<&[&str]>) -> Self {
        let desktop_ids = desktop.unwrap_or_default();
        let fallback_ids = fallback.unwrap_or_default();
        let desktop_ids = &desktop_ids[..desktop_ids.len().min(COMPARISON_LIMIT)];
        let fallback_ids = &fallback_ids[..fallback_ids.len().min(COMPARISON_LIMIT)];
        let mut overlap = 0;
        let mut displacement = 0;
        for (rank, id) in desktop_ids.iter().enumerate() {
            if let Some(other_rank) = fallback_ids.iter().rposition(|other| other == id) {
                overlap += 1;
                displacement += rank.abs_diff(other_rank);
            }
        }
        Self {
            desktop_failed: desktop.is_none(),
            fallback_failed: fallback.is_none(),
            same_first: !desktop_ids.is_empty() && desktop_ids.first() == fallback_ids.first(),
            exact_order: desktop_ids == fallback_ids,
            overlap,
            displacement,
        }
    }
}

#[derive(Default)]
pub(in crate::ui) struct SearchDiagnostics {
    pub comparisons: usize,
    pub failures: usize,
    first_agreements: usize,
    exact_agreements: usize,
    total_overlap: usize,
    total_displacement: usize,
}

impl SearchDiagnostics {
    pub(super) fn record(&mut self, comparison: SearchComparison) {
        self.comparisons += 1;
        self.failures +=
            usize::from(comparison.desktop_failed) + usize::from(comparison.fallback_failed);
        self.first_agreements += usize::from(comparison.same_first);
        self.exact_agreements += usize::from(comparison.exact_order);
        self.total_overlap += comparison.overlap;
        self.total_displacement += comparison.displacement;
    }

    pub(in crate::ui) fn first_result_agreement(&self) -> Option<f64> {
        ratio(self.first_agreements, self.comparisons)
    }

    pub(in crate::ui) fn mean_overlap(&self) -> Option<f64> {
        ratio(self.total_overlap, self.comparisons)
    }

    pub(in crate::ui) fn mean_displacement(&self) -> Option<f64> {
        ratio(self.total_displacement, self.total_overlap)
    }
}

fn ratio(numerator: usize, denominator: usize) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_the_electron_aggregate_and_counts_failed_searches() {
        let mut diagnostics = SearchDiagnostics::default();
        assert_eq!(diagnostics.first_result_agreement(), None);
        assert_eq!(diagnostics.mean_displacement(), None);
        diagnostics.record(SearchComparison::measure(
            Some(&["a", "b", "c"]),
            Some(&["a", "c", "d"]),
        ));
        assert_eq!(diagnostics.first_result_agreement(), Some(1.0));
        assert_eq!(diagnostics.exact_agreements, 0);
        assert_eq!(diagnostics.mean_overlap(), Some(2.0));
        assert_eq!(diagnostics.mean_displacement(), Some(0.5));

        diagnostics.record(SearchComparison::measure(None, None));
        assert_eq!(diagnostics.comparisons, 2);
        assert_eq!(diagnostics.failures, 2);
        assert_eq!(diagnostics.first_result_agreement(), Some(0.5));
        assert_eq!(diagnostics.exact_agreements, 1);
        assert_eq!(diagnostics.mean_overlap(), Some(1.0));
        assert_eq!(diagnostics.mean_displacement(), Some(0.5));
    }

    #[test]
    fn limits_both_rankings_to_ten_before_comparing() {
        let desktop = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "extra"];
        let fallback = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "missing"];
        let comparison = SearchComparison::measure(Some(&desktop), Some(&fallback));
        assert!(comparison.exact_order);
        assert_eq!(comparison.overlap, 10);
        assert_eq!(comparison.displacement, 0);
    }
}
