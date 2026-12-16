-- Panel tabs may name files outside the checkout as absolute paths.
return function(path: string, root: string?): string
	if root == nil or root == "" or string.sub(path, 1, 1) == "/"
		or string.match(path, "^%a:[/\\]") or string.sub(path, 1, 2) == "\\\\" then
		return path
	end
	return `{(string.gsub(root, "/+$", ""))}/{path}`
end
