//! LiveMaker preview menus (`PrevMenuNew`) described by `.lpm` XML files.
use crate::gal::Bitmap;
use crate::persist::{Reader as SaveReader, Writer};
use crate::read::{cp932, invalid};
use quick_xml::{Reader, events::Event};
use std::io;

/// One `<Item>` of a `<PrevMenu>` file. Image paths are relative to the `.lpm` folder.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct ItemSpec {
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub path: String,
    pub hover_path: String,
    pub group: i32,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct MenuSpec {
    pub background: String,
    pub width: i32,
    pub height: i32,
    pub items: Vec<ItemSpec>,
}

pub(crate) fn parse(bytes: &[u8]) -> io::Result<MenuSpec> {
    let xml = cp932(bytes)?;
    let mut reader = Reader::from_str(&xml);
    let mut spec = MenuSpec::default();
    let mut path: Vec<String> = Vec::new();
    let mut item: Option<ItemSpec> = None;
    loop {
        match reader.read_event().map_err(|e| invalid(e.to_string()))? {
            Event::Start(tag) => {
                let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
                if name == "Item" {
                    item = Some(ItemSpec::default());
                }
                path.push(name);
            }
            Event::End(_) => {
                if path.pop().as_deref() == Some("Item") {
                    spec.items.extend(item.take());
                }
            }
            Event::Text(text) => {
                let value = text.decode().map_err(|e| invalid(e.to_string()))?;
                let value = value.trim();
                let number = || value.parse::<i32>().unwrap_or(0);
                match (path.last().map(String::as_str), item.as_mut()) {
                    (Some("Name"), Some(item)) => item.name = value.into(),
                    (Some("Left"), Some(item)) => item.left = number(),
                    (Some("Top"), Some(item)) => item.top = number(),
                    (Some("Path"), Some(item)) => item.path = value.into(),
                    (Some("InImagePath"), Some(item)) => item.hover_path = value.into(),
                    (Some("Group"), Some(item)) => item.group = number(),
                    (Some("BGFile"), None) => spec.background = value.into(),
                    (Some("Width"), None) => spec.width = number(),
                    (Some("Height"), None) => spec.height = number(),
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !xml.contains("<PrevMenu") {
        return Err(invalid("expected a PrevMenu document"));
    }
    Ok(spec)
}

/// Resolve an image named in a `.lpm` file against the menu file's folder.
pub(crate) fn sibling(menu_path: &str, file: &str) -> String {
    let mut parts: Vec<&str> = menu_path.split(['\\', '/']).collect();
    parts.pop();
    for part in file.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("\\")
}

#[derive(Clone, Debug)]
pub(crate) struct MenuItem {
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub normal: Option<Bitmap>,
    pub hover: Option<Bitmap>,
    pub group: i32,
    pub enabled: bool,
    pub visible: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Menu {
    pub items: Vec<MenuItem>,
    pub hovered: Option<usize>,
    pub auto_close: bool,
}

impl Menu {
    /// Pixel data comes from the owning component's `.lpm`; text menus need only this data.
    pub(crate) fn encode(&self, w: &mut Writer) {
        w.len(self.items.len());
        for item in &self.items {
            w.str(&item.name);
            for value in [item.left, item.top, item.width, item.height, item.group] {
                w.i32(value);
            }
            w.bool(item.enabled);
            w.bool(item.visible);
            w.bool(item.selected);
        }
        w.bool(self.hovered.is_some());
        if let Some(index) = self.hovered {
            w.u64(index as u64);
        }
        w.bool(self.auto_close);
    }

    pub(crate) fn decode(r: &mut SaveReader<'_>) -> io::Result<Self> {
        let mut items = Vec::new();
        for _ in 0..r.len()? {
            items.push(MenuItem {
                name: r.str()?,
                left: r.i32()?,
                top: r.i32()?,
                width: r.i32()?,
                height: r.i32()?,
                group: r.i32()?,
                enabled: r.bool()?,
                visible: r.bool()?,
                selected: r.bool()?,
                normal: None,
                hover: None,
            });
        }
        let hovered = if r.bool()? {
            Some(usize::try_from(r.u64()?).map_err(|_| invalid("saved menu hover index"))?)
        } else {
            None
        };
        Ok(Self {
            items,
            hovered,
            auto_close: r.bool()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_background_and_items_in_order() {
        let xml = "<?xml version=\"1.0\" encoding=\"Shift_JIS\" ?>\n<PrevMenu><Version>200</Version>\
            <BGFile>bg.gal</BGFile><Width>960</Width><Height>540</Height><Button>\
            <Item><Left>232</Left><Top>150</Top><Path>a.gal</Path><Name>Button01</Name>\
            <Group>0</Group><InImagePath>as.gal</InImagePath></Item>\
            <Item><Left>568</Left><Top>150</Top><Path>b.gal</Path><Name>Button02</Name>\
            <Group>1</Group><InImagePath></InImagePath></Item></Button></PrevMenu>";
        let spec = parse(xml.as_bytes()).unwrap();
        assert_eq!(spec.background, "bg.gal");
        assert_eq!((spec.width, spec.height), (960, 540));
        assert_eq!(spec.items.len(), 2);
        assert_eq!(spec.items[0].name, "Button01");
        assert_eq!(spec.items[0].hover_path, "as.gal");
        assert_eq!((spec.items[1].left, spec.items[1].group), (568, 1));
        assert_eq!(
            sibling("グラフィック\\システム\\m.lpm", "bg.gal"),
            "グラフィック\\システム\\bg.gal"
        );
        assert_eq!(
            sibling(
                "グラフィック\\システム\\m.lpm",
                "..\\シナリオナビ\\開始.gal"
            ),
            "グラフィック\\シナリオナビ\\開始.gal"
        );
    }
}
