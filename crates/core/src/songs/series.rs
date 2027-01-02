//! The series asked about last, for the downloads that are episodes of it.

use std::sync::Arc;

use jellyfin::{Item, Client};
use tokio::sync::Mutex;

#[derive(Default)]
struct Known {
    id: String,
    series: Arc<Item>,
    episodes: Option<Arc<Vec<Item>>>,
}

/// One for each time that several are looked up, so that it doesn't get old.
#[derive(Default)]
pub struct LastSeries(Mutex<Option<Known>>);

impl LastSeries {
    pub(super) async fn item(&self, jf: &Client, id: &str) -> Result<Arc<Item>, jellyfin::Error> {
        let mut last = self.0.lock().await;
        if let Some(known) = last.as_ref().filter(|k| k.id == id) {
            return Ok(known.series.clone());
        }
        let series = Arc::new(jf.item(id).await?);
        *last = Some(Known { id: id.into(), series: series.clone(), episodes: None });
        Ok(series)
    }

    /// With all its episodes.
    pub(super) async fn whole(&self, jf: &Client, id: &str) -> Result<(Arc<Item>, Arc<Vec<Item>>), jellyfin::Error> {
        let mut last = self.0.lock().await;
        let (series, episodes) = match last.as_ref().filter(|k| k.id == id) {
            Some(Known { series, episodes: Some(episodes), .. }) => return Ok((series.clone(), episodes.clone())),
            Some(known) => (known.series.clone(), Arc::new(jf.episodes(id, None).await?)),
            None => {
                let (series, episodes) = tokio::try_join!(jf.item(id), jf.episodes(id, None))?;
                (Arc::new(series), Arc::new(episodes))
            }
        };
        *last = Some(Known { id: id.into(), series: series.clone(), episodes: Some(episodes.clone()) });
        Ok((series, episodes))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[tokio::test]
    async fn the_server_is_asked_once_for_the_episodes_of_a_series() {
        let server = MockServer::start().await;
        for (at, answer) in [("/Items/s", json!({ "Id": "s" })), ("/Shows/s/Episodes", json!({ "Items": [{ "Id": "e" }] }))] {
            Mock::given(path(at)).respond_with(ResponseTemplate::new(200).set_body_json(answer)).expect(1).mount(&server).await;
        }
        let test = || "test".to_owned();
        let device = jellyfin::DeviceInfo { client: test(), device: test(), device_id: test(), version: test() };
        let session = jellyfin::Session { access_token: test(), user_id: test(), user_name: test(), server_id: test() };
        let jf = Client::new(&server.uri(), device).unwrap().with_session(session);
        let last = LastSeries::default();
        for _ in 0..3 {
            assert_eq!(last.item(&jf, "s").await.unwrap().id, "s");
            assert_eq!(last.whole(&jf, "s").await.unwrap().1.len(), 1);
        }
    }
}
