use guiraffe_flow::{Flow, core::*};
use guiraffe_gpui::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let graph = Graph::from_parts(
        [
            Node::new(1, "Input", guiraffe_flow::core::Point::new(100., 160.)),
            Node::new(2, "Transform", guiraffe_flow::core::Point::new(420., 160.)),
            Node::new(3, "Output", guiraffe_flow::core::Point::new(740., 300.)),
        ],
        [
            Edge {
                label: "signal".into(),
                animated: true,
                ..Edge::new(1, 1, 2)
            },
            Edge::new(2, 2, 3),
        ],
    )?;
    guiraffe_gpui::application().run(move |cx| {
        guiraffe_components::kit::init(cx);
        let result =
            guiraffe_components::kit::base::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| match Flow::new(graph, cx) {
                    Ok(flow) => flow,
                    Err(error) => panic!("validated demo: {error}"),
                })
            });
        if let Err(error) = result {
            eprintln!("{error}");
        }
    });
    Ok(())
}
