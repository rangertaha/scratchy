job "rtl.lu" {
  title      = "RTL Lëtzebuerg"
  lang       = "lb"
  enabled    = false
  schedule   = "59 19 * * *"
  domains    = ["www.rtl.lu"]
  start_urls = ["https://www.rtl.lu/news/national", "https://www.rtl.lu/news/international"]

  rule {
    id            = "articles"
    allow         = ["^/(?:news|sport|kultur|lifestyle)/[a-z0-9-]+/[a-z0-9-]+-\\d{6,}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/news/(?:national|international|panorama|meenung|faktencheck)$"]
    content_types = ["html"]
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
        value    = "h1 [class*='ArticleDefault_headingTitle']"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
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
        kind     = "css"
        value    = "[class*='ArticleDefault_text'] p"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "article p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$[*]['@graph'][?(@['@type']=='Article' || @['@type']=='NewsArticle')].author[*].name"
        priority = 4
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:author']@content"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[*]['@graph'][?(@['@type']=='Article' || @['@type']=='NewsArticle')].datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[*]['@graph'][?(@['@type']=='Article' || @['@type']=='NewsArticle')].dateModified"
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
