use windows::{
    core::Result,
    Data::Pdf::PdfDocument,
    Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat},
    Media::Ocr::OcrEngine,
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
};

fn read(engine: &OcrEngine, stream: &InMemoryRandomAccessStream) -> Result<String> {
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(stream)?.join()?;
    if decoder.PixelHeight()? > OcrEngine::MaxImageDimension()?
        || decoder.PixelWidth()? > OcrEngine::MaxImageDimension()?
    {
        return Ok(String::new());
    }
    let bitmap = decoder
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)?
        .join()?;
    let lines = engine.RecognizeAsync(&bitmap)?.join()?.Lines()?;
    let mut text = Vec::new();
    for line in lines {
        text.push(line.Text()?.to_string());
    }
    Ok(text.join("\n"))
}

fn scan(bytes: &[u8]) -> Result<Vec<String>> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    if !bytes.starts_with(b"%PDF-") {
        return Ok(vec![read(&engine, &stream)?]);
    }
    stream.Seek(0)?;
    let document = PdfDocument::LoadFromStreamAsync(&stream)?.join()?;
    let count = document.PageCount()?;
    if count as usize > super::MAX_PAGES {
        return Ok(Vec::new());
    }
    let mut pages = Vec::new();
    for index in 0..count {
        let page = document.GetPage(index)?;
        let image = InMemoryRandomAccessStream::new()?;
        page.RenderToStreamAsync(&image)?.join()?;
        pages.push(read(&engine, &image)?);
    }
    Ok(pages)
}

pub(super) fn extract(bytes: &[u8]) -> Option<Vec<String>> {
    scan(bytes).ok()
}
