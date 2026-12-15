-- Known renderer failures follow the language chosen in Settings. Unknown
-- device errors retain their details so a failed read remains diagnosable.
local M = {}
local keys = {
	["This PDF is too large or complex to preview."] = "files.pdf.too_complex",
	["This PDF is damaged or unsupported."] = "files.pdf.invalid",
	["Encrypted or password-protected PDFs cannot be previewed."] = "files.pdf.encrypted",
	["PDF exceeds 32 MiB preview limit"] = "files.pdf.too_large",
	["PDF preview timed out."] = "files.pdf.timeout",
	["The PDF transfer timed out. Try opening it again."] = "files.pdf.transfer_timeout",
	["Could not start the PDF renderer."] = "files.pdf.start_failed",
	["Unsupported PDF page dimensions."] = "files.pdf.dimensions",
	["The PDF renderer stopped unexpectedly."] = "files.pdf.renderer_stopped",
	["Update Zeron to use this here."] = "files.pdf.unsupported",
}

function M.message(err: any): string
	local message = if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
	local key = keys[message]
	if not key and (string.find(message, "Unknown method", 1, true) or string.find(message, "unknown method", 1, true)) then
		key = "files.pdf.unsupported"
	end
	return if key then ui.t(key):get() else message
end

return M
