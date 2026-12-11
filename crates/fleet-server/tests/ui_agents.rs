//! The Agents tab of the bundled UI, laid out in headless Chromium against the real Operator plane
//! (DEV-ui-tests-drive-headless-chromium): the heads of the fleet's table at the widths an
//! operator's browser has.

mod browser;
mod support;

use browser::Ui;

/// Each head of the Agents table whose label is wider than its column, by the label and the
/// widths, as the page lays them out.
const OVERFLOWING_HEADS: &str = "JSON.stringify([...document.querySelectorAll('#head-row th')]
   .filter((th) => th.scrollWidth > th.clientWidth)
   .map((th) => `${th.textContent.trim()}: ${th.scrollWidth} > ${th.clientWidth}`))";

/// At a desktop browser's widths, every head of the Agents table fits its column, so no label is
/// written across its neighbour's; from 1440 px on the table fits the page without scrolling,
/// and below it the table scrolls rather than squeeze its columns.
/// Verifies: DEV-ui-tests-drive-headless-chromium
#[tokio::test]
async fn every_head_of_the_agents_table_fits_its_column() {
    let server = support::spawn().await;
    let ui = Ui::open(&format!("http://{}/", server.rest_addr)).await;
    for width in [1280, 1440, 1920] {
        ui.resize(width, 900).await;
        assert_eq!(
            ui.eval::<i64>("window.innerWidth").await,
            width,
            "the window's width"
        );
        let overflowing: Vec<String> =
            serde_json::from_str(&ui.eval::<String>(OVERFLOWING_HEADS).await).expect("json");
        assert!(
            overflowing.is_empty(),
            "at {width} px, heads wider than their columns: {overflowing:?}"
        );
        let scrolls: bool = ui
            .eval(
                "(() => { const w = document.querySelector('#head-row').closest('.table-wrap'); \
                   return w.scrollWidth > w.clientWidth; })()",
            )
            .await;
        assert_eq!(
            scrolls,
            width < 1440,
            "at {width} px, the table scrolls: {scrolls}"
        );
    }
    // Only the Agents table keeps a width of its own; the others still take their container's.
    let floored: Vec<String> = serde_json::from_str(
        &ui.eval::<String>(
            "JSON.stringify([...document.querySelectorAll('table:not(.agents)')]
               .map((t) => getComputedStyle(t).minWidth).filter((w) => w !== '0px' && w !== 'auto'))",
        )
        .await,
    )
    .expect("json");
    assert!(
        floored.is_empty(),
        "other tables with a minimum width: {floored:?}"
    );
    ui.finish().await;
}
