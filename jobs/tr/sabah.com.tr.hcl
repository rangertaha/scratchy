job "sabah.com.tr" {
  title    = "Sabah"
  lang     = "tr"
  enabled  = false
  schedule = "38 12 * * *"
  domains  = ["www.sabah.com.tr"]
  start_urls = [
    "https://www.sabah.com.tr/rss/anasayfa.xml",
    "https://www.sabah.com.tr/rss/gundem.xml",
    "https://www.sabah.com.tr/rss/ekonomi.xml",
    "https://www.sabah.com.tr/rss/dunya.xml",
    "https://www.sabah.com.tr/rss/spor.xml",
  ]

  rule {
    id = "articles"
    allow = [
      "^/[a-z0-9-]+(/[a-z0-9-]+)?/\\d{4}/\\d{2}/\\d{2}/[a-z0-9-]+$",
      "^/[a-z0-9-]+(/[a-z0-9-]+)?/[a-z0-9-]+-\\d{7}$",
    ]
    deny          = ["^/(video|galeri|webtv|advertorial|[a-z0-9-]+/galeri)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "feeds"
    allow         = ["^/rss/[a-z-]+\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1.pageTitle, h1[data-page]"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].headline"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = ".newsBox > p, .page.flex-grow-1 > p"
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".authors small"
        priority = 2
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author..name"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[name='datePublished']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[name='dateModified']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].dateModified"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
