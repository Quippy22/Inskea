use super::*;

impl Chart {
    fn render_inner(&self, show_label: bool, zoom: f64) -> leptos::View {
        let opacity = self.data.style.opacity;
        if zoom < super::LodTier::FULL_DETAIL_ZOOM
            && (self.data.width * zoom < 64.0 || self.data.height * zoom < 64.0)
        {
            let x = self.data.world_point.x;
            let y = self.data.world_point.y;
            let w = self.data.width;
            let h = self.data.height;
            let fill = super::utils::fill_paint(&self.data.style.fill_color);
            let stroke = self.data.style.stroke_color.to_hex();
            let sw = self.data.style.stroke_width;
            let body = view! {
                <rect
                    x=x
                    y=y
                    width=w
                    height=h
                    fill=fill
                    stroke=stroke
                    stroke-width=sw
                    opacity=opacity
                />
            }
            .into_view();
            return super::utils::SvgTransform::for_data(&self.data).wrap_view(body);
        }

        let graph = self.scene_graph();

        let card_view = graph.card.map(|c| {
            view! {
                <rect
                    x=c.x
                    y=c.y
                    width=c.w
                    height=c.h
                    rx=c.rx
                    ry=c.rx
                    fill=c.fill
                    fill-opacity=c.fill_opacity
                    stroke=c.stroke
                    stroke-width=c.stroke_width
                    stroke-dasharray=c.stroke_dasharray
                />
            }
        });

        let lines_view: Vec<_> = graph
            .lines
            .into_iter()
            .map(|l| {
                view! {
                    <line
                        x1=l.x1
                        y1=l.y1
                        x2=l.x2
                        y2=l.y2
                        stroke=l.stroke
                        stroke-width=l.stroke_width
                        stroke-dasharray=l.stroke_dasharray
                        opacity=l.opacity
                    />
                }
            })
            .collect();

        let rects_view: Vec<_> = graph
            .rects
            .into_iter()
            .map(|r| {
                view! {
                    <rect
                        x=r.x
                        y=r.y
                        width=r.w
                        height=r.h
                        rx=r.rx
                        ry=r.rx
                        fill=r.fill
                        fill-opacity=r.fill_opacity
                        stroke=r.stroke
                        stroke-width=r.stroke_width
                        stroke-dasharray=r.stroke_dasharray
                    />
                }
            })
            .collect();

        let paths_view: Vec<_> = graph
            .paths
            .into_iter()
            .map(|p| {
                view! {
                    <path
                        d=p.d
                        fill=p.fill
                        fill-opacity=p.fill_opacity
                        stroke=p.stroke
                        stroke-width=p.stroke_width
                        stroke-dasharray=p.stroke_dasharray
                        stroke-linecap=p.linecap
                        stroke-linejoin=p.linejoin
                    />
                }
            })
            .collect();

        let circles_view: Vec<_> = graph
            .circles
            .into_iter()
            .map(|c| {
                view! {
                    <circle
                        cx=c.cx
                        cy=c.cy
                        r=c.r
                        fill=c.fill
                        stroke=c.stroke
                        stroke-width=c.stroke_width
                    />
                }
            })
            .collect();

        let texts_view: Vec<_> = graph
            .texts
            .into_iter()
            .filter(|t| super::embedded_text::should_render_label(t.font_size, zoom))
            .map(|t| {
                let weight = if t.bold { "600" } else { "400" };
                view! {
                    <text
                        x=t.x
                        y=t.y
                        fill=t.fill
                        font-size=t.font_size
                        font-family=FONT_STACK
                        font-weight=weight
                        text-anchor=t.anchor
                        opacity=t.opacity
                        pointer-events="none"
                        style="user-select: none; -webkit-user-select: none;"
                    >
                        {t.text}
                    </text>
                }
            })
            .collect();

        let body = view! {
            <g opacity=opacity>
                {card_view}
                {lines_view}
                {rects_view}
                {paths_view}
                {circles_view}
                {texts_view}
            </g>
        }
        .into_view();

        let rotated = super::utils::SvgTransform::for_data(&self.data).wrap_view(body);
        super::utils::render_box_with_label(
            &self.data,
            rotated,
            show_label,
            zoom,
            crate::model::elements::embedded_text::layout_rectangle,
        )
    }
}

impl Render for Chart {
    fn render(&self, zoom: f64) -> leptos::View {
        self.render_inner(true, zoom)
    }

    fn render_label_mask(&self) -> leptos::View {
        self.render_inner(false, 1.0)
    }
}
