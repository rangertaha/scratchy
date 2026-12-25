# Without rules a job crawls its whole domain and keeps everything it finds
# on each page: title, text, headings, metadata, images, links and
# structured data.
job "everything" {
  start_urls = ["https://quotes.toscrape.com/"]

  settings {
    page_limit  = 100
    depth_limit = 3 # links from the start URL
    delay       = "250ms"
  }
}
