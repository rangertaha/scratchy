# Follow a shop's listing pages and extract each product.
job "books" {
  domains    = ["books.toscrape.com"]
  start_urls = ["https://books.toscrape.com/"]

  # The listing pages: only their links matter.
  rule {
    id    = "listings"
    allow = ["^/$", "^/(index|catalogue/page-\\d+)\\.html$"]
  }

  # The product pages: extract, and go no further.
  rule {
    id        = "books"
    allow     = ["^/catalogue/[^/]+_\\d+/index\\.html$"]
    follow    = false
    extractor = "book"
  }

  extractor "book" {
    unique = ["upc"]

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = ".product_main h1"
      }
    }

    prop "upc" {
      required = true
      selector {
        kind  = "xpath"
        value = "//th[text()='UPC']/following-sibling::td"
      }
    }

    prop "price" {
      type = "number"
      selector {
        kind  = "css"
        value = ".product_main .price_color"
      }
    }

    prop "in_stock" {
      type = "number"
      selector {
        kind  = "css"
        value = ".product_main .availability"
        then {
          kind  = "regex"
          value = "\\((\\d+) available\\)"
        }
      }
    }

    prop "image" {
      selector {
        kind  = "attr"
        value = "#product_gallery img@src"
        transform "absolute_url" {}
      }
    }
  }

  settings {
    page_limit  = 60
    delay       = "100ms"
    export_file = true
  }
}
