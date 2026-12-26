job "sozcu.com.tr" {
  title    = "Sözcü"
  lang     = "tr"
  enabled  = false
  schedule = "53 23 * * *"
  domains  = ["www.sozcu.com.tr"]
  start_urls = [
    "https://www.sozcu.com.tr/feeds-rss-category-gundem",
    "https://www.sozcu.com.tr/feeds-rss-category-dunya",
    "https://www.sozcu.com.tr/feeds-rss-category-ekonomi",
  ]

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+-p\\d+$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "feeds"
    allow         = ["^/feeds-rss-category-[a-z-]+$"]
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
        value    = "article h1, h1.fw-bold"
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
        value = ".article-body > p"
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 2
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
