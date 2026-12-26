# output

Where a finished image goes besides the editor's own Save and Copy: the image file formats, a PDF, the printer,
a mail message, another program, and the text read out of it.
Owns encoding and decoding by format, the hand-written one-page PDF, the Print and OpenURI portal calls,
`xdg-email` and the `tesseract` OCR program.
Not here: PNG chunks, folders and file names (`../save.rs`), the clipboard (`../clipboard.rs`), the editor window.

- `format.rs` - the formats (PNG, JPEG, WebP, BMP, GIF, TIFF) by extension or setting, JPEG quality, encode, decode
- `mod.rs` - the output module list
- `ocr.rs` - reading the text in an image with tesseract, in the installed languages
- `pdf.rs` - a one-page A4 PDF holding the image as a JPEG, written by hand
- `print.rs` - printing a PDF through the XDG Print portal's dialog
- `send.rs` - a new mail message with the file attached (`xdg-email`), and the portal's Open with dialog
