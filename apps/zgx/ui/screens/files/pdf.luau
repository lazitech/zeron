-- A PDF is a virtual list: only visible rows and their neighbours render.
local api = require("@app/screens/files/api")
local message = require("@app/screens/files/pdf_messages").message
type Pdf = { id: string, pages: { number } }
type RowProps = { pdf: Pdf, page: number, width: State<number>, scale: any }

-- Charge both the RGBA bitmap and its atlas copy against 64 MiB. The list
-- mounts one neighbour at either end. Work out the largest such window over
-- the document, so scrolling does not keep changing the requested scale.
local PIXELS = 8 * 1024 * 1024
local function budget_scale(pdf: Pdf, width: number, viewport: number, gap: number): number
	if width < 1 or viewport < 1 then return 0 end
	local count = #pdf.pages - 1
	if count < 1 then return 1 end
	local tops = { 0 }
	for i = 1, count do
		tops[i + 1] = tops[i] + math.max(1, width * (pdf.pages[i + 1] - pdf.pages[i])) + gap
	end
	local last, max_ratio, max_count = 1, 0, 0
	for first = 1, count do
		-- The first row may be visible at its very bottom. Include rows whose
		-- top touches the far edge, plus the list's neighbour on each side.
		while last <= count and tops[last] <= tops[first + 1] + viewport do last += 1 end
		local lo = math.max(1, first - 1)
		local hi = math.min(count, last)
		max_ratio = math.max(max_ratio, pdf.pages[hi + 1] - pdf.pages[lo])
		max_count = math.max(max_count, hi - lo + 1)
	end
	-- Round up widths and heights conservatively, including one-pixel pages.
	local available = PIXELS * 0.99
	local max_width = (math.sqrt(max_count * max_count + available * max_ratio) - max_count) / max_ratio
	return math.max(1, max_width - 1) / width
end

-- Request ids only need to be unique among this script's pages.
local requests = 0

local Page = ui.component(function(props: RowProps): Node
	local src = ui.use_state("")
	local error = ui.use_state("")
	local generation = 0
	local outstanding: string? = nil
	local function drop_outstanding()
		if outstanding then
			api.pdf_cancel(props.pdf.id, outstanding)
			outstanding = nil
		end
	end
	ui.on_cleanup(function()
		generation += 1
		drop_outstanding()
	end)
	ui.effect(function()
		local width = props.width:get()
		local scale = props.scale:get()
		generation += 1
		drop_outstanding()
		local mine = generation
		if width < 1 or scale <= 0 then return end
		ui.after(150, function()
			-- Scrolled away or resized during the pause: render nothing.
			if generation ~= mine then return end
			requests += 1
			local request = tostring(requests)
			outstanding = request
			api.pdf_render(props.pdf.id, props.page - 1, math.floor(width), scale, request):after(function(result: any)
				if outstanding == request then outstanding = nil end
				if generation == mine then
					error:set("")
					src:set(result.src)
				end
			end, function(err: any)
				if outstanding == request then outstanding = nil end
				if generation == mine then error:set(message(err)) end
			end)
		end)
	end)
	return ui.column {
		w_full = true, h_full = true, pb = "$space.4", items = "center",
		ui.presence(function(): string
			if error:get() ~= "" then return "error" end
			if src:get() ~= "" then return "page" end
			return "loading"
		end, function(kind: string): Node
			if kind == "page" then
				return ui.image { src = function() return src:get() end, w_full = true, h_full = true, fit = "contain" }
			end
			return ui.column { w_full = true, h_full = true, items = "center", justify = "center",
				ui.text {
					function() return if kind == "error" then error:get() else ui.t("files.pdf.loading_page"):get() end,
					literal = true, color = "$text.secondary", text_size = "$font.size.sm", wrap = true,
				},
			}
		end),
	}
end)

return ui.component(function(props: { pdf: Pdf }): Node
	local width = ui.use_state(0)
	local viewport = ui.use_state(0)
	local offset = ui.use_state(0)
	local gap = (ui.theme.get("space.4") :: number?) or 16
	local heights = ui.computed(function(): { number }
		local w = width:get()
		local out: { number } = {}
		for i = 2, #props.pdf.pages do
			out[i - 1] = math.max(1, w * (props.pdf.pages[i] - props.pdf.pages[i - 1])) + gap
		end
		return out
	end)
	local scale = ui.computed(function(): number
		local limit = budget_scale(props.pdf, width:get(), viewport:get(), gap)
		return math.min(limit, (ui.window.zoom:get() or 1) * (api.pdf_scale:get() or 1))
	end)
	return ui.list {
		id = "file-pdf-preview", w_full = true, h_full = true, offset = offset, overscan = 1,
		on_resize = function(size: { w: number, h: number })
			width:set(math.max(0, math.floor(size.w)))
			viewport:set(math.max(0, math.ceil(size.h)))
		end,
		heights = function() return heights:get() end,
		key = function(i: number) return tostring(i) end,
		row = function(key: string, _index: State<number>): Node
			return Page { pdf = props.pdf, page = tonumber(key) or 1, width = width, scale = scale }
		end,
	}
end)
