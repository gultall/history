local clicks = 0
function on_click(event)
    assert(event.control == "save")
    clicks = clicks + 1
    if event.document == 2 then error("read-only document") end
    assert(clicks == event.document)
    return clicks
end
