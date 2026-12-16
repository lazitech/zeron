local view = require("./wallpaper_library_fixture")
-- Reproduce a keyed loading status restored without a live scan callback.
require("@app/screens/settings/wallpaper_library").status:set("loading")
return view
