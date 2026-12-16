use super::{Page, Transport};
use serde_json::json;

impl<T: Transport> Page<'_, T> {
    /// Back-end node IDs refer to the current document. Resolving a reference
    /// into a different isolated execution context fails instead of targeting
    /// whatever now occupies the old screen coordinates.
    pub(super) fn tree(
        &mut self,
        query: Option<&str>,
        interactive: bool,
    ) -> Result<String, String> {
        let ax = self.send("Accessibility.getFullAXTree", json!({}))?;
        let nodes = ax["nodes"]
            .as_array()
            .ok_or("The page has no accessibility tree")?;
        let needle = query.map(str::to_lowercase);
        let mut lines = Vec::new();
        let mut size = 0;
        for node in nodes {
            if node["ignored"] == true {
                continue;
            }
            let Some(id) = node["backendDOMNodeId"].as_u64() else {
                continue;
            };
            let role = node["role"]["value"].as_str().unwrap_or("");
            if matches!(role, "" | "none" | "generic" | "InlineTextBox" | "Iframe") {
                continue;
            }
            if interactive
                && !matches!(
                    role,
                    "button"
                        | "textbox"
                        | "slider"
                        | "combobox"
                        | "link"
                        | "radio"
                        | "menuitem"
                        | "option"
                        | "checkbox"
                        | "switch"
                        | "spinbutton"
                        | "searchbox"
                        | "tab"
                        | "listbox"
                        | "treeitem"
                )
            {
                continue;
            }
            // Never return the AX value, description, HTML or attributes.
            let name: String = node["name"]["value"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(180)
                .collect();
            if name.is_empty() && role == "StaticText" {
                continue;
            }
            if needle
                .as_ref()
                .is_some_and(|s| !format!("{role} {name}").to_lowercase().contains(s))
            {
                continue;
            }
            let mut line = format!("@e{id} {role} {}", json!(name));
            if let Some(properties) = node["properties"].as_array() {
                for p in properties {
                    if let Some(key @ ("disabled" | "checked" | "selected" | "expanded")) =
                        p["name"].as_str()
                        && (p["value"]["value"] == true || p["value"]["value"] == "true")
                    {
                        line.push(' ');
                        line.push_str(key);
                    }
                }
            }
            if query.is_some() {
                // Query geometry only for matching nodes. An AX node can
                // represent a text fragment with no corresponding element.
                let Ok(object) = self.send(
                    "DOM.resolveNode",
                    json!({"backendNodeId":id,"executionContextId":self.context}),
                ) else {
                    continue;
                };
                let Some(object) = object["object"]["objectId"].as_str() else {
                    continue;
                };
                let reply=self.send("Runtime.callFunctionOn",json!({"functionDeclaration":r##"function(){
                    if (!(this instanceof Element) || !this.isConnected || this.ownerDocument !== document) return null;
                    const r=this.getBoundingClientRect();
                    if (!r.width || !r.height) return null;
                    return {box:[r.left,r.top,r.width,r.height].map(Math.round),selector:this.id?"#"+CSS.escape(this.id):""};
                }"##,"objectId":object,"returnByValue":true}));
                let _ = self.send("Runtime.releaseObject", json!({"objectId":object}));
                let value = Self::result(reply?)?;
                if !value["box"].is_array() {
                    continue;
                }
                line.push_str(&format!(
                    " {} {}",
                    value["box"],
                    value["selector"].as_str().unwrap_or("")
                ));
            }
            size += line.len() + 1;
            if size > 65536 {
                break;
            }
            lines.push(line);
            if lines.len() >= if query.is_some() { 40 } else { 400 } {
                break;
            }
        }
        Ok(lines.join("\n"))
    }
}
