from django.contrib import admin

from .models import Person, Profile, Address, NationalID



class ProfileInline(admin.TabularInline):
    model = Profile
    fk_name = "person"


class AddressInline(admin.TabularInline):
    model = Address
    fk_name = "person"


class NationalIDInline(admin.TabularInline):
    model = NationalID
    fk_name = "person"


@admin.register(Person)
class PersonAdmin(admin.ModelAdmin):
    list_display = ('full_name', 'dob')
    inlines = [
        AddressInline,
        ProfileInline,
        NationalIDInline,
    ]

