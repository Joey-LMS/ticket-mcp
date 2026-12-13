import yaml

from . import URL, conflict, save


def install(path):
    old = path.read_bytes().decode()
    root = yaml.compose(old, Loader=yaml.SafeLoader)
    if (
        not isinstance(root, yaml.SequenceNode)
        or root.flow_style
        or root.start_mark.column != 0
    ):
        raise SystemExit("需要顶层块列表格式的 Cordis 配置，请按 README 手动合并。")
    row = {
        "id": "mcp-ticket",
        "name": "@deepseek-ai/dsh-mcp-client",
        "config": {"serverName": "ticket", "transport": "streamable-http", "url": URL},
    }
    for node in root.value:
        if not isinstance(node, yaml.MappingNode):
            conflict()
        fields = {k.value: v for k, v in node.value}
        config = fields.get("config")
        if isinstance(config, yaml.MappingNode) and any(
            k.value == "serverName" and v.value == "ticket" for k, v in config.value
        ):
            if yaml.safe_load(yaml.serialize(node)) != row:
                conflict()
            return
        if "id" in fields and fields["id"].value == row["id"]:
            conflict()
    new = old + "\n" + yaml.safe_dump([row], sort_keys=False)
    yaml.compose(new, Loader=yaml.SafeLoader)
    save(path, old, new)
